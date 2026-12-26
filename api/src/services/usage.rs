//! Counts public image requests, the settings they use, background renders and upstream
//! calls by the hour.
//!
//! Counting only touches memory. [`Usage::flush`] adds the counts to the database once
//! a minute and on shutdown, so a crash loses about a minute. The counts tell no titles
//! apart, and only keys that exist get counts of their own, so that the tables stay
//! small whatever is requested.

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::ops::{AddAssign, Deref};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, Statement, TransactionTrait, Value};
use serde::Serialize;

use crate::cache::ImageType;
use crate::error::AppError;
use crate::services::setting_pairs::{self, Pair};

const HOUR: i64 = 3600;
const DAY: i64 = 86_400;

/// How long counts are kept. The longest range starts later than this.
pub const RETENTION_SECS: i64 = 90 * DAY;

/// Stands for the free key, which has no row in `api_keys`. Real ids start at 1.
pub const FREE_KEY_ID: i32 = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Answered from memory or disk, with a stale image too.
    Hit,
    /// The image was made for this request, or for another one it waited with.
    Render,
    /// Sent to a `/c/` address.
    Redirect,
    ClientError,
    ServerError,
    /// Not a request: a stale image was made again.
    BackgroundRender,
}

/// Columns of `usage_images`, in the order of [`Outcome`].
const OUTCOME_COLUMNS: [&str; 6] =
    ["hits", "renders", "redirects", "client_errors", "server_errors", "background_renders"];
const CALL_COLUMNS: [&str; 2] = ["calls", "errors"];

/// Where the value of a setting came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingOrigin {
    /// A query parameter of the request, and it differs from the server's default.
    Url,
    /// A query parameter that sets what is the default anyway.
    UrlDefault,
    /// The API key's own settings, if it differs from the default. A key saves all
    /// settings at once, so most are the same.
    ApiKey,
    Defaults,
}

/// Columns of `usage_settings`, in the order of [`SettingOrigin`].
const ORIGIN_COLUMNS: [&str; 4] = ["url_changed", "url_default", "from_api_key", "from_defaults"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingValue {
    Code(&'static str),
    Number(i32),
}

impl From<&'static str> for SettingValue {
    fn from(code: &'static str) -> Self {
        Self::Code(code)
    }
}

impl From<SettingValue> for Value {
    fn from(value: SettingValue) -> Self {
        match value {
            SettingValue::Code(code) => code.into(),
            SettingValue::Number(n) => n.to_string().into(),
        }
    }
}

/// A setting that a request used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsedSetting {
    pub setting: &'static str,
    pub value: SettingValue,
    pub origin: SettingOrigin,
}

/// The one setting with several values at once. A request that excludes sources counts
/// for each of them, and once for [`ANY_SOURCE`]; one that excludes none for `""`.
pub const RATINGS_EXCLUDE: &str = "ratings_exclude";
pub const ANY_SOURCE: &str = "*";

/// Counts by the unix time their hour began at, and what was counted.
#[derive(Default)]
struct Counts {
    images: HashMap<(i64, ImageType), [i64; OUTCOME_COLUMNS.len()]>,
    api_keys: HashMap<(i64, i32), i64>,
    upstream: HashMap<(i64, &'static str), [i64; CALL_COLUMNS.len()]>,
    settings: HashMap<(i64, &'static str, SettingValue), [i64; ORIGIN_COLUMNS.len()]>,
    /// By the day instead of the hour, as there can be thousands.
    setting_pairs: HashMap<(i64, ImageType, Pair), i64>,
}

impl Counts {
    fn is_empty(&self) -> bool {
        self.images.is_empty()
            && self.api_keys.is_empty()
            && self.upstream.is_empty()
            && self.settings.is_empty()
            && self.setting_pairs.is_empty()
    }

    fn merge(&mut self, other: Counts) {
        for (key, counts) in other.images {
            add_all(self.images.entry(key).or_default(), counts);
        }
        for (key, count) in other.api_keys {
            *self.api_keys.entry(key).or_default() += count;
        }
        for (key, counts) in other.upstream {
            add_all(self.upstream.entry(key).or_default(), counts);
        }
        for (key, counts) in other.settings {
            add_all(self.settings.entry(key).or_default(), counts);
        }
        for (key, count) in other.setting_pairs {
            *self.setting_pairs.entry(key).or_default() += count;
        }
    }
}

fn add_all<const N: usize>(to: &mut [i64; N], counts: [i64; N]) {
    for (sum, n) in to.iter_mut().zip(counts) {
        *sum += n;
    }
}

const SHARDS: usize = 32;

/// See the module documentation.
#[derive(Default)]
pub struct Usage {
    /// Each thread counts in its own shard (unless there are very many threads), so
    /// requests don't wait for each other. A flush empties a shard under its lock:
    /// every count is either in what it took or in what the next one takes.
    shards: [Mutex<Counts>; SHARDS],
    /// Taken from the shards but not saved yet, which stay here if saving fails.
    /// Locked for the whole of a flush.
    unsaved: tokio::sync::Mutex<Counts>,
}

fn lock(shard: &Mutex<Counts>) -> MutexGuard<'_, Counts> {
    shard.lock().unwrap_or_else(PoisonError::into_inner)
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn hour_of(time: i64) -> i64 {
    time - time.rem_euclid(HOUR)
}

impl Usage {
    fn shard(&self) -> MutexGuard<'_, Counts> {
        static THREADS: AtomicUsize = AtomicUsize::new(0);
        thread_local! {
            static SHARD: Cell<usize> = Cell::new(THREADS.fetch_add(1, Ordering::Relaxed) % SHARDS);
        }
        lock(&self.shards[SHARD.get()])
    }

    /// Count a request, or a background render. `api_key_id` is `None` when the
    /// request had no valid key, or was turned away before the key was looked up.
    pub fn record(&self, kind: ImageType, outcome: Outcome, api_key_id: Option<i32>) {
        self.record_at(now(), kind, outcome, api_key_id);
    }

    pub fn record_at(&self, time: i64, kind: ImageType, outcome: Outcome, api_key_id: Option<i32>) {
        let hour = hour_of(time);
        let mut counts = self.shard();
        counts.images.entry((hour, kind)).or_default()[outcome as usize] += 1;
        if let Some(id) = api_key_id {
            *counts.api_keys.entry((hour, id)).or_default() += 1;
        }
    }

    /// Count the settings of a request, and which of them were chosen together
    /// (see [`setting_pairs::pairs`]).
    pub fn record_settings(&self, kind: ImageType, settings: &[UsedSetting], pairs: &[Pair]) {
        self.record_settings_at(now(), kind, settings, pairs);
    }

    pub fn record_settings_at(&self, time: i64, kind: ImageType, settings: &[UsedSetting], pairs: &[Pair]) {
        let hour = hour_of(time);
        let mut counts = self.shard();
        for &UsedSetting { setting, value, origin } in settings {
            counts.settings.entry((hour, setting, value)).or_default()[origin as usize] += 1;
        }
        let day = time - time.rem_euclid(DAY);
        for &pair in pairs {
            *counts.setting_pairs.entry((day, kind, pair)).or_default() += 1;
        }
    }

    /// Count an attempt to reach an upstream service.
    pub fn upstream_call(&self, service: &'static str) {
        self.add_upstream(service, [1, 0]);
    }

    /// Count that such an attempt failed: no complete answer or an unreadable one, a
    /// 429 or a 5xx, or a 401 or 403 from an API.
    pub fn upstream_error(&self, service: &'static str) {
        self.add_upstream(service, [0, 1]);
    }

    fn add_upstream(&self, service: &'static str, counts: [i64; 2]) {
        // TMDB's image downloads count as TMDB, like Fanart.tv's do as Fanart.tv.
        let service = service.strip_suffix("-cdn").unwrap_or(service);
        add_all(self.shard().upstream.entry((hour_of(now()), service)).or_default(), counts);
    }

    /// Add what was counted since the last flush to the database. If that fails, the
    /// next flush tries again. Waits for a flush that is under way.
    pub async fn flush(&self, db: &DatabaseConnection) -> Result<(), AppError> {
        let mut unsaved = self.unsaved.lock().await;
        for shard in &self.shards {
            let counts = std::mem::take(&mut *lock(shard));
            unsaved.merge(counts);
        }
        if unsaved.is_empty() {
            return Ok(());
        }
        save(db, &unsaved).await?;
        *unsaved = Counts::default();
        Ok(())
    }

    /// [`flush`](Self::flush), logging a failure.
    pub async fn flush_or_warn(&self, db: &DatabaseConnection) {
        if let Err(e) = self.flush(db).await {
            tracing::warn!(error = %e, "failed to save usage counts, keeping them for the next time");
        }
    }
}

async fn save(db: &DatabaseConnection, counts: &Counts) -> Result<(), AppError> {
    // Writes first, so the busy timeout applies (see `db::begin_write`).
    let txn = db.begin().await?;
    let images = counts.images.iter().map(|(&(hour, kind), n)| (hour, [kind.db_value().into()], &n[..]));
    add_to_table(&txn, "usage_images", ["kind"], &OUTCOME_COLUMNS, images).await?;
    let api_keys = counts.api_keys.iter().map(|(&(hour, id), n)| (hour, [id.into()], std::slice::from_ref(n)));
    add_to_table(&txn, "usage_api_keys", ["api_key_id"], &["requests"], api_keys).await?;
    let upstream = counts.upstream.iter().map(|(&(hour, service), n)| (hour, [service.into()], &n[..]));
    add_to_table(&txn, "usage_upstream", ["service"], &CALL_COLUMNS, upstream).await?;
    let settings =
        counts.settings.iter().map(|(&(hour, setting, value), n)| (hour, [setting.into(), value.into()], &n[..]));
    add_to_table(&txn, "usage_settings", ["setting", "value"], &ORIGIN_COLUMNS, settings).await?;
    // Both orders of a pair have the same codes: the second adds to the first.
    let pairs = counts.setting_pairs.iter().map(|((day, kind, pair), n)| {
        let [a, b] = setting_pairs::codes(pair);
        (*day, [kind.db_value().into(), a.into(), b.into()], std::slice::from_ref(n))
    });
    add_to_table(&txn, "usage_setting_pairs", ["kind", "a", "b"], &["requests"], pairs).await?;
    txn.commit().await?;
    Ok(())
}

/// Add counts to the rows of these hours and keys, creating those that are missing.
async fn add_to_table<'a, const K: usize>(
    db: &impl ConnectionTrait,
    table: &str,
    keys: [&str; K],
    columns: &[&str],
    rows: impl Iterator<Item = (i64, [Value; K], &'a [i64])>,
) -> Result<(), AppError> {
    let rows: Vec<_> = rows.collect();
    let row_sql = format!("(?{})", ", ?".repeat(K + columns.len()));
    let sums: Vec<String> = columns.iter().map(|c| format!("{c} = {c} + excluded.{c}")).collect();
    let keys = keys.join(", ");
    // SQLite limits the parameters of a statement.
    for rows in rows.chunks(500) {
        let sql = format!(
            "INSERT INTO {table} (hour, {keys}, {}) VALUES {} ON CONFLICT(hour, {keys}) DO UPDATE SET {}",
            columns.join(", "),
            vec![row_sql.as_str(); rows.len()].join(", "),
            sums.join(", "),
        );
        let values = rows.iter().flat_map(|(hour, keys, counts)| {
            [Value::from(*hour)].into_iter().chain(keys.iter().cloned()).chain(counts.iter().map(|&n| n.into()))
        });
        db.execute(sql_with(&sql, values)).await?;
    }
    Ok(())
}

pub(super) fn sql_with(sql: &str, values: impl IntoIterator<Item = Value>) -> Statement {
    Statement::from_sql_and_values(DbBackend::Sqlite, sql, values)
}

/// Delete counts from before the retention period. Returns the number of rows.
pub async fn delete_expired(db: &impl ConnectionTrait, now: i64) -> Result<u64, AppError> {
    let mut deleted = 0;
    for table in ["usage_images", "usage_api_keys", "usage_upstream", "usage_settings", "usage_setting_pairs"] {
        let sql = format!("DELETE FROM {table} WHERE hour < ?");
        deleted += db.execute(sql_with(&sql, [(now - RETENTION_SECS).into()])).await?.rows_affected();
    }
    Ok(deleted)
}

/// An HTTP client for an upstream service, and where to count its calls.
#[derive(Clone)]
pub struct CountedClient {
    pub http: reqwest::Client,
    pub usage: Arc<Usage>,
}

impl Deref for CountedClient {
    type Target = reqwest::Client;
    fn deref(&self) -> &reqwest::Client {
        &self.http
    }
}

/// Counts that nobody reads.
impl From<reqwest::Client> for CountedClient {
    fn from(http: reqwest::Client) -> Self {
        Self { http, usage: Default::default() }
    }
}

// --- Report ---

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsageRange {
    Day,
    Week,
    Month,
    Quarter,
}

impl UsageRange {
    pub fn parse(s: &str) -> Result<Self, AppError> {
        [Self::Day, Self::Week, Self::Month, Self::Quarter]
            .into_iter()
            .find(|range| range.as_str() == s)
            .ok_or_else(|| AppError::BadRequest("range must be 24h, 7d, 30d or 90d".into()))
    }

    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Day => "24h",
            Self::Week => "7d",
            Self::Month => "30d",
            Self::Quarter => "90d",
        }
    }

    /// Length and number of the buckets.
    fn buckets(self) -> (i64, usize) {
        match self {
            Self::Day => (HOUR, 24),
            Self::Week => (DAY, 7),
            Self::Month => (DAY, 30),
            Self::Quarter => (DAY, 90),
        }
    }

    /// Start and end time, the latter in the future.
    pub(super) fn bounds(self, now: i64) -> (i64, i64) {
        let (bucket_secs, bucket_count) = self.buckets();
        let end = now - now.rem_euclid(bucket_secs) + bucket_secs;
        (end - bucket_secs * bucket_count as i64, end)
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct RequestCounts {
    /// All of the following but the background renders.
    pub requests: i64,
    pub hits: i64,
    pub renders: i64,
    pub redirects: i64,
    pub client_errors: i64,
    pub server_errors: i64,
    pub background_renders: i64,
}

impl AddAssign<[i64; OUTCOME_COLUMNS.len()]> for RequestCounts {
    fn add_assign(&mut self, counts: [i64; OUTCOME_COLUMNS.len()]) {
        let [hits, renders, redirects, client_errors, server_errors, background_renders] = counts;
        self.requests += hits + renders + redirects + client_errors + server_errors;
        self.hits += hits;
        self.renders += renders;
        self.redirects += redirects;
        self.client_errors += client_errors;
        self.server_errors += server_errors;
        self.background_renders += background_renders;
    }
}

#[derive(Debug, Serialize)]
pub struct UsageBucket {
    pub start: i64,
    #[serde(flatten)]
    pub counts: RequestCounts,
}

#[derive(Debug, Serialize)]
pub struct UpstreamUsage {
    pub service: String,
    pub calls: i64,
    pub errors: i64,
}

#[derive(Debug, Serialize)]
pub struct ApiKeyUsage {
    pub id: i32,
    pub name: String,
    pub requests: i64,
}

#[derive(Debug, Serialize)]
pub struct SettingValueUsage {
    pub value: String,
    pub requests: i64,
}

#[derive(Debug, Default, Serialize)]
pub struct SettingUsage {
    /// Requests for images that this setting has an effect on: the sum of `from_url`,
    /// `from_api_key` and `from_defaults`.
    pub requests: i64,
    pub from_url: i64,
    /// Those of `from_url` that differ from the default.
    pub url_changed: i64,
    pub from_api_key: i64,
    pub from_defaults: i64,
    /// Most used first.
    pub values: Vec<SettingValueUsage>,
}

/// Body of `GET /api/admin/stats/usage`.
#[derive(Debug, Serialize)]
pub struct UsageReport {
    pub range: &'static str,
    pub bucket_secs: i64,
    /// The oldest hour with counts.
    pub tracking_since: Option<i64>,
    pub totals: RequestCounts,
    pub buckets: Vec<UsageBucket>,
    pub by_kind: BTreeMap<&'static str, RequestCounts>,
    pub upstream: Vec<UpstreamUsage>,
    /// Requests with a valid key, including keys that `api_keys` leaves out.
    pub keyed_requests: i64,
    pub api_keys: Vec<ApiKeyUsage>,
    /// The oldest hour with counts of settings, which began later than the others.
    pub settings_since: Option<i64>,
    pub settings: BTreeMap<String, SettingUsage>,
}

const MAX_API_KEYS: i64 = 20;

pub async fn report(db: &impl ConnectionTrait, range: UsageRange, now: i64) -> Result<UsageReport, AppError> {
    let (bucket_secs, bucket_count) = range.buckets();
    let (start, end) = range.bounds(now);

    let mut totals = RequestCounts::default();
    let mut buckets: Vec<UsageBucket> = (0..bucket_count as i64)
        .map(|i| UsageBucket { start: start + i * bucket_secs, counts: RequestCounts::default() })
        .collect();
    let mut by_kind: BTreeMap<_, _> =
        ImageType::ALL.into_iter().map(|kind| (kind.label(), RequestCounts::default())).collect();
    let sums = OUTCOME_COLUMNS.map(|c| format!("SUM({c}) AS {c}")).join(", ");
    let sql = format!(
        "SELECT (hour - ?1) / ?2 AS bucket, kind, {sums} FROM usage_images \
         WHERE hour >= ?1 AND hour < ?3 GROUP BY bucket, kind"
    );
    for row in db.query_all(sql_with(&sql, [start.into(), bucket_secs.into(), end.into()])).await? {
        let mut counts = [0; OUTCOME_COLUMNS.len()];
        for (count, column) in counts.iter_mut().zip(OUTCOME_COLUMNS) {
            *count = row.try_get("", column)?;
        }
        totals += counts;
        buckets[row.try_get::<i64>("", "bucket")? as usize].counts += counts;
        let kind: String = row.try_get("", "kind")?;
        if let Some(kind) = ImageType::ALL.into_iter().find(|k| k.db_value() == kind) {
            *by_kind.entry(kind.label()).or_default() += counts;
        }
    }

    let sql = "SELECT service, SUM(calls) AS calls, SUM(errors) AS errors FROM usage_upstream \
               WHERE hour >= ? AND hour < ? GROUP BY service ORDER BY calls DESC, service";
    let upstream = db
        .query_all(sql_with(sql, [start.into(), end.into()]))
        .await?
        .iter()
        .map(|row| {
            Ok(UpstreamUsage {
                service: row.try_get("", "service")?,
                calls: row.try_get("", "calls")?,
                errors: row.try_get("", "errors")?,
            })
        })
        .collect::<Result<_, AppError>>()?;

    // Leaves out keys that were deleted: their names are gone.
    let sql = "SELECT u.id, COALESCE(k.name, 'Free key') AS name, u.requests FROM \
               (SELECT api_key_id AS id, SUM(requests) AS requests FROM usage_api_keys \
                WHERE hour >= ? AND hour < ? GROUP BY api_key_id) u \
               LEFT JOIN api_keys k ON k.id = u.id WHERE k.id IS NOT NULL OR u.id = ? \
               ORDER BY u.requests DESC, u.id LIMIT ?";
    let api_keys = db
        .query_all(sql_with(sql, [start.into(), end.into(), FREE_KEY_ID.into(), MAX_API_KEYS.into()]))
        .await?
        .iter()
        .map(|row| {
            Ok(ApiKeyUsage {
                id: row.try_get("", "id")?,
                name: row.try_get("", "name")?,
                requests: row.try_get("", "requests")?,
            })
        })
        .collect::<Result<_, AppError>>()?;

    // Read after the keys, so that counts saved in between can't make a share exceed 100%.
    let sql = "SELECT COALESCE(SUM(requests), 0) AS requests FROM usage_api_keys WHERE hour >= ? AND hour < ?";
    let keyed_requests = match db.query_one(sql_with(sql, [start.into(), end.into()])).await? {
        Some(row) => row.try_get("", "requests")?,
        None => 0,
    };

    let sql = "SELECT MIN(hour) AS hour FROM (SELECT MIN(hour) AS hour FROM usage_images \
               UNION ALL SELECT MIN(hour) FROM usage_upstream)";
    let tracking_since = match db.query_one(sql_with(sql, [])).await? {
        Some(row) => row.try_get("", "hour")?,
        None => None,
    };

    let (settings_since, settings) = settings_report(db, start, end).await?;

    Ok(UsageReport {
        range: range.as_str(),
        bucket_secs,
        tracking_since,
        totals,
        buckets,
        by_kind,
        upstream,
        keyed_requests,
        api_keys,
        settings_since,
        settings,
    })
}

async fn settings_report(
    db: &impl ConnectionTrait,
    start: i64,
    end: i64,
) -> Result<(Option<i64>, BTreeMap<String, SettingUsage>), AppError> {
    let sums = ORIGIN_COLUMNS.map(|c| format!("SUM({c}) AS {c}")).join(", ");
    let sql = format!(
        "SELECT setting, value, {sums} FROM usage_settings WHERE hour >= ? AND hour < ? GROUP BY setting, value"
    );
    let mut settings: BTreeMap<String, SettingUsage> = BTreeMap::new();
    for row in db.query_all(sql_with(&sql, [start.into(), end.into()])).await? {
        let setting: String = row.try_get("", "setting")?;
        let value: String = row.try_get("", "value")?;
        let mut counts = [0; ORIGIN_COLUMNS.len()];
        for (count, column) in counts.iter_mut().zip(ORIGIN_COLUMNS) {
            *count = row.try_get("", column)?;
        }
        let [url_changed, url_default, from_api_key, from_defaults] = counts;
        let from_url = url_changed + url_default;
        let requests = from_url + from_api_key + from_defaults;

        let is_source = setting == RATINGS_EXCLUDE && !value.is_empty() && value != ANY_SOURCE;
        let usage = settings.entry(setting).or_default();
        if !is_source {
            usage.requests += requests;
            usage.from_url += from_url;
            usage.url_changed += url_changed;
            usage.from_api_key += from_api_key;
            usage.from_defaults += from_defaults;
        }
        if value != ANY_SOURCE {
            usage.values.push(SettingValueUsage { value, requests });
        }
    }
    for usage in settings.values_mut() {
        usage.values.sort_by(|a, b| b.requests.cmp(&a.requests).then_with(|| a.value.cmp(&b.value)));
    }

    let since = match db.query_one(sql_with("SELECT MIN(hour) AS hour FROM usage_settings", [])).await? {
        Some(row) => row.try_get("", "hour")?,
        None => None,
    };
    Ok((since, settings))
}
