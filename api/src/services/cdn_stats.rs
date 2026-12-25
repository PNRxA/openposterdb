//! Fetches from Cloudflare how many requests for `/c/` addresses its cache answered.
//!
//! [`CdnStats::keep_current`] asks once an hour and saves counts by hour and kind of
//! image; the admin page only reads what was saved. The kinds are told apart by the
//! filters of the query, so Cloudflare is never asked for a path.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::AddAssign;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use chrono::{DateTime, SecondsFormat};
use reqwest::StatusCode;
use sea_orm::{ConnectionTrait, DatabaseConnection, Value as SqlValue};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use zeroize::Zeroizing;

use crate::cache::ImageType;
use crate::config::Config;
use crate::error::{redact_url_secrets, AppError};
use crate::image::cdn::route_segment;
use crate::services::usage::{hour_of, sql_with, UsageRange, DAY, HOUR, RETENTION_SECS};

const ENDPOINT: &str = "https://api.cloudflare.com/client/v4/graphql";

/// Time that Cloudflare gets to complete the counts of an hour.
const DELAY_SECS: i64 = 15 * 60;
const RETRY_SECS: i64 = 10 * 60;

/// Pause between requests. Cloudflare allows 300 queries in 5 minutes, and a request
/// may count as five: one per kind of image and one for the whole.
const PAUSE: Duration = Duration::from_secs(6);

/// Most rows to ask for per kind. A day has 24 for each cache status that occurs.
const MAX_ROWS: usize = 1000;

const LIMITS_QUERY: &str = "query ($zoneTag: string) { viewer { zones(filter: {zoneTag: $zoneTag}) { \
    settings { httpRequestsAdaptiveGroups { enabled maxDuration notOlderThan maxPageSize } } } } }";

/// Why the last run failed, as told to the admin page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// Cloudflare doesn't accept the token.
    Unauthorized,
    /// The token may not read the analytics of the zone.
    NoPermission,
    ZoneNotFound,
    /// The zone's plan doesn't include these analytics.
    Unavailable,
    RateLimited,
    /// No answer, or a 5xx.
    Unreachable,
    Unexpected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LastError {
    pub kind: ErrorKind,
    pub at: i64,
}

/// A failure with the details that are only logged.
#[derive(Debug)]
struct Failure {
    kind: ErrorKind,
    message: String,
    /// The hours asked for are older than Cloudflare gives out.
    too_old: bool,
}

impl Failure {
    fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into(), too_old: false }
    }

    fn unexpected(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Unexpected, message)
    }
}

impl From<reqwest::Error> for Failure {
    fn from(e: reqwest::Error) -> Self {
        // Not sent at all, as the token can't be put in a header.
        let kind = if e.is_builder() { ErrorKind::Unauthorized } else { ErrorKind::Unreachable };
        Self::new(kind, redact_url_secrets(e).to_string())
    }
}

impl From<AppError> for Failure {
    fn from(e: AppError) -> Self {
        Self::unexpected(e.to_string())
    }
}

/// See the module documentation.
pub struct CdnStats {
    zone: String,
    token: Zeroizing<String>,
    /// Not a `CountedClient`: these calls aren't made for images.
    http: reqwest::Client,
    endpoint: String,
    pause: Duration,
    /// Of the last run, `None` if that succeeded or the current one has fetched the last day.
    last_error: Mutex<Option<LastError>>,
    /// The last day is saved, and a run goes on with older hours.
    backfilling: AtomicBool,
}

impl CdnStats {
    pub fn new(zone: String, token: String, http: reqwest::Client) -> Self {
        Self {
            zone,
            token: Zeroizing::new(token),
            http,
            endpoint: ENDPOINT.into(),
            pause: PAUSE,
            last_error: Mutex::default(),
            backfilling: AtomicBool::new(false),
        }
    }

    /// `None` unless both variables are set.
    pub fn from_config(config: &Config, http: reqwest::Client) -> Option<Self> {
        let missing = match (&config.cloudflare_zone_id, &config.cloudflare_analytics_token) {
            (Some(zone), Some(token)) => return Some(Self::new(zone.clone(), token.clone(), http)),
            (None, None) => return None,
            (None, Some(_)) => "CLOUDFLARE_ZONE_ID",
            (Some(_), None) => "CLOUDFLARE_ANALYTICS_TOKEN",
        };
        tracing::warn!("CDN statistics are off: they need CLOUDFLARE_ZONE_ID and CLOUDFLARE_ANALYTICS_TOKEN, but {missing} is not set");
        None
    }

    /// Use a local mock server, without pauses.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_endpoint(mut self, endpoint: &str) -> Self {
        self.endpoint = endpoint.into();
        self.pause = Duration::ZERO;
        self
    }

    /// Fetch now and then every hour, forever.
    pub async fn keep_current(&self, db: &DatabaseConnection) {
        loop {
            let result = self.run(db, chrono::Utc::now().timestamp()).await;
            let delay = match result {
                Ok(()) => until_next_run(chrono::Utc::now().timestamp()),
                Err(_) => RETRY_SECS,
            };
            tokio::time::sleep(Duration::from_secs(delay as u64)).await;
        }
    }

    /// Fetch the last day again, and older hours that are missing or were fetched too
    /// early. What was saved before a failure is kept.
    pub async fn run(&self, db: &impl ConnectionTrait, now: i64) -> Result<(), ErrorKind> {
        let result = self.fetch_all(db, now).await.map_err(|failure| {
            tracing::warn!(kind = ?failure.kind, error = %self.loggable(&failure), "failed to fetch CDN statistics");
            failure.kind
        });
        *self.last_error.lock().unwrap_or_else(PoisonError::into_inner) =
            result.err().map(|kind| LastError { kind, at: now });
        self.backfilling.store(false, Ordering::SeqCst);
        result
    }

    fn loggable(&self, failure: &Failure) -> String {
        failure.message.replace(self.token.as_str(), "[REDACTED]").chars().take(300).collect()
    }

    async fn fetch_all(&self, db: &impl ConnectionTrait, now: i64) -> Result<(), Failure> {
        let zone: ZoneLimits = self.query(LIMITS_QUERY, json!({ "zoneTag": self.zone })).await?;
        let limits = zone.settings.unwrap_or_default().http_requests_adaptive_groups.unwrap_or_default();
        if limits.enabled == Some(false) {
            return Err(Failure::new(ErrorKind::Unavailable, "the zone has no httpRequestsAdaptiveGroups"));
        }
        let max_rows = limits.max_page_size.unwrap_or(MAX_ROWS).min(MAX_ROWS);
        let max_hours = limits.max_duration.unwrap_or(DAY).clamp(HOUR, DAY) / HOUR;
        let end = hour_of(now - DELAY_SECS);
        let earliest = earliest_hour(now, limits.not_older_than.unwrap_or(DAY));
        if earliest >= end {
            return Err(Failure::new(ErrorKind::Unavailable, "Cloudflare keeps no complete hour"));
        }

        // Cloudflare still changes recent hours, so they are always fetched again.
        let recent = earliest.max(end - DAY);
        let mut windows = windows(hours_back(recent, end), max_hours);
        let saved = final_hours(db, earliest, recent).await?;
        windows.extend(self::windows(hours_back(earliest, recent).filter(|h| !saved.contains(h)), max_hours));

        for (i, &(start, end)) in windows.iter().enumerate() {
            if i > 0 {
                tokio::time::sleep(self.pause).await;
            }
            match self.fetch(start, end, max_rows).await {
                Ok(counts) => {
                    // Before the last day is saved, so that nobody sees it without this.
                    if windows.get(i + 1).is_some_and(|&(_, end)| end <= recent) {
                        *self.last_error.lock().unwrap_or_else(PoisonError::into_inner) = None;
                        self.backfilling.store(true, Ordering::SeqCst);
                    }
                    save(db, start, end, &counts, now).await?;
                }
                // The rest is older still.
                Err(e) if e.too_old && end <= recent => {
                    tracing::info!(before = end, error = %self.loggable(&e), "older CDN statistics are out of reach");
                    break;
                }
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    async fn fetch(&self, start: i64, end: i64, max_rows: usize) -> Result<Counts, Failure> {
        let variables = json!({ "zoneTag": self.zone, "start": rfc3339(start), "end": rfc3339(end) });
        let rows = self.query(&counts_query(max_rows), variables).await?;
        count_rows(rows, start, end, max_rows)
    }

    /// Send a query and return what it says about the zone.
    async fn query<T: DeserializeOwned>(&self, query: &str, variables: Value) -> Result<T, Failure> {
        let body = json!({ "query": query, "variables": variables });
        let response = self.http.post(&self.endpoint).bearer_auth(self.token.as_str()).json(&body).send().await?;
        let status = response.status();
        let mut body: Value = serde_json::from_slice(&response.bytes().await?).unwrap_or_default();
        // Most errors come with status 200.
        let errors = body["errors"].as_array().map_or(&[][..], Vec::as_slice);
        if !errors.is_empty() || !status.is_success() {
            return Err(classify(status, errors));
        }
        let Some(zones) = body.pointer_mut("/data/viewer/zones").and_then(Value::as_array_mut) else {
            return Err(Failure::unexpected("the answer has neither data nor errors"));
        };
        let Some(zone) = zones.first_mut() else {
            return Err(Failure::new(ErrorKind::ZoneNotFound, "the answer has no zone"));
        };
        serde_json::from_value(zone.take()).map_err(|e| Failure::unexpected(format!("unknown answer: {e}")))
    }
}

/// What a failed answer means. `errors` are GraphQL's or those of Cloudflare's REST API.
fn classify(status: StatusCode, errors: &[Value]) -> Failure {
    let messages: Vec<&str> = errors.iter().filter_map(|e| e["message"].as_str()).collect();
    let text = messages.join("; ").to_lowercase();
    let says = |parts: &[&str]| parts.iter().any(|part| text.contains(part));
    let denied = errors.iter().any(|e| e["extensions"]["code"] == "authz");

    let kind = if status == StatusCode::TOO_MANY_REQUESTS || says(&["rate limit"]) {
        ErrorKind::RateLimited
    } else if says(&["does not have permission"]) {
        ErrorKind::NoPermission
    } else if says(&["does not have access to the"]) {
        ErrorKind::Unavailable
    } else if says(&["zone not found"]) {
        ErrorKind::ZoneNotFound
    } else if status == StatusCode::UNAUTHORIZED
        || says(&["unauthorized", "authentication error", "invalid api token", "invalid access token", "invalid request headers"])
    {
        ErrorKind::Unauthorized
    } else if status == StatusCode::FORBIDDEN || denied {
        ErrorKind::NoPermission
    } else if status.is_server_error() {
        ErrorKind::Unreachable
    } else {
        ErrorKind::Unexpected
    };
    Failure {
        kind,
        message: format!("HTTP {}: {}", status.as_u16(), messages.join("; ")),
        too_old: kind == ErrorKind::Unexpected && says(&["cannot request data older than"]),
    }
}

// --- Hours to fetch ---

/// The first whole hour that Cloudflare still has and we don't delete yet. Stays an
/// hour clear of Cloudflare's limit, which moves on while we fetch.
fn earliest_hour(now: i64, not_older_than: i64) -> i64 {
    hour_of(now - not_older_than.saturating_sub(HOUR).min(RETENTION_SECS) + HOUR - 1)
}

/// The hours from `start` to before `end`, newest first.
fn hours_back(start: i64, end: i64) -> impl Iterator<Item = i64> {
    (1..=(end - start) / HOUR).map(move |i| end - i * HOUR)
}

/// Join hours, given newest first, into windows (start and end) of up to `max_hours`.
fn windows(hours: impl Iterator<Item = i64>, max_hours: i64) -> Vec<(i64, i64)> {
    let mut windows: Vec<(i64, i64)> = Vec::new();
    for hour in hours {
        match windows.last_mut() {
            Some((start, end)) if *start == hour + HOUR && *end - hour <= max_hours * HOUR => *start = hour,
            _ => windows.push((hour, hour + HOUR)),
        }
    }
    windows
}

/// Seconds until the next hour is complete at Cloudflare.
fn until_next_run(now: i64) -> i64 {
    HOUR - (now - DELAY_SECS).rem_euclid(HOUR)
}

fn rfc3339(time: i64) -> String {
    DateTime::from_timestamp(time, 0).unwrap_or_default().to_rfc3339_opts(SecondsFormat::Secs, true)
}

// --- Cloudflare's answers ---

#[derive(Deserialize)]
struct ZoneLimits {
    settings: Option<Settings>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    http_requests_adaptive_groups: Option<Limits>,
}

/// Times are in seconds.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Limits {
    enabled: Option<bool>,
    max_duration: Option<i64>,
    not_older_than: Option<i64>,
    max_page_size: Option<usize>,
}

/// Requests of one hour with one cache status. `count` already makes up for sampling.
#[derive(Deserialize)]
struct Row {
    count: i64,
    sum: Sum,
    dimensions: Dimensions,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Sum {
    edge_response_bytes: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Dimensions {
    datetime_hour: String,
    cache_status: Option<String>,
}

fn counts_query(max_rows: usize) -> String {
    let kinds = ImageType::ALL.map(|kind| {
        format!(
            "{}: httpRequestsAdaptiveGroups(limit: {max_rows}, orderBy: [datetimeHour_ASC], \
             filter: {{datetime_geq: $start, datetime_lt: $end, requestSource: \"eyeball\", \
             clientRequestPath_like: \"/c/%/{}/%\"}}) \
             {{ count sum {{ edgeResponseBytes }} dimensions {{ datetimeHour cacheStatus }} }}",
            kind.label(),
            route_segment(kind),
        )
    });
    format!(
        "query ($zoneTag: string, $start: Time, $end: Time) {{ viewer {{ zones(filter: {{zoneTag: $zoneTag}}) {{ {} }} }} }}",
        kinds.join(" ")
    )
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct CdnCounts {
    /// All requests. Those that are neither of the next two went to this server.
    pub requests: i64,
    /// Answered from the CDN's cache.
    pub hits: i64,
    /// Answered by Cloudflare before it looked in the cache, e.g. blocked.
    pub no_cache: i64,
    /// Sent to visitors, for all requests.
    pub bytes: i64,
}

impl AddAssign for CdnCounts {
    fn add_assign(&mut self, other: Self) {
        self.requests += other.requests;
        self.hits += other.hits;
        self.no_cache += other.no_cache;
        self.bytes += other.bytes;
    }
}

impl CdnCounts {
    fn of_status(cache_status: Option<&str>, requests: i64, bytes: i64) -> Self {
        let (hits, no_cache) = match cache_status {
            // `updating`: Cloudflare refreshes its copy in the background. `stale`: it could
            // not get a new one from us. Both are answered from the cache.
            Some("hit" | "stale" | "updating") => (requests, 0),
            Some("none" | "unknown") => (0, requests),
            _ => (0, 0),
        };
        Self { requests, hits, no_cache, bytes }
    }
}

type Counts = HashMap<(i64, ImageType), CdnCounts>;

/// Add up the rows of each hour and kind.
fn count_rows(rows: HashMap<String, Vec<Row>>, start: i64, end: i64, max_rows: usize) -> Result<Counts, Failure> {
    let mut counts = Counts::new();
    for kind in ImageType::ALL {
        let rows = rows
            .get(kind.label())
            .ok_or_else(|| Failure::unexpected(format!("the answer has no {} counts", kind.label())))?;
        // There may be more, and too low numbers are worse than none.
        if rows.len() >= max_rows {
            return Err(Failure::unexpected(format!("more than {max_rows} rows in a window")));
        }
        for row in rows {
            let hour = &row.dimensions.datetime_hour;
            let time = DateTime::parse_from_rfc3339(hour)
                .ok()
                .map(|t| t.timestamp())
                .filter(|&t| t == hour_of(t) && (start..end).contains(&t))
                .ok_or_else(|| Failure::unexpected(format!("unexpected hour {hour:?}")))?;
            *counts.entry((time, kind)).or_default() +=
                CdnCounts::of_status(row.dimensions.cache_status.as_deref(), row.count, row.sum.edge_response_bytes);
        }
    }
    Ok(counts)
}

// --- Database ---

async fn saved_hours(db: &impl ConnectionTrait, start: i64, end: i64) -> Result<HashSet<i64>, AppError> {
    let sql = "SELECT DISTINCT hour FROM usage_cdn WHERE hour >= ? AND hour < ?";
    let rows = db.query_all(sql_with(sql, [start.into(), end.into()])).await?;
    Ok(rows.iter().map(|row| row.try_get("", "hour")).collect::<Result<_, _>>()?)
}

/// The saved hours that were last fetched when Cloudflare no longer changed them.
async fn final_hours(db: &impl ConnectionTrait, start: i64, end: i64) -> Result<HashSet<i64>, AppError> {
    let sql = "SELECT DISTINCT hour FROM usage_cdn WHERE hour >= ? AND hour < ? AND fetched_at >= hour + ?";
    let rows = db.query_all(sql_with(sql, [start.into(), end.into(), DAY.into()])).await?;
    Ok(rows.iter().map(|row| row.try_get("", "hour")).collect::<Result<_, _>>()?)
}

/// Replace the counts of every hour of a window, also those without requests: an hour
/// that has no rows was never fetched.
async fn save(db: &impl ConnectionTrait, start: i64, end: i64, counts: &Counts, now: i64) -> Result<(), AppError> {
    let rows: Vec<_> = hours_back(start, end).flat_map(|hour| ImageType::ALL.map(|kind| (hour, kind))).collect();
    // One statement, so all or nothing.
    let sql = format!(
        "INSERT INTO usage_cdn (hour, kind, requests, hits, no_cache, bytes, fetched_at) VALUES {} \
         ON CONFLICT(hour, kind) DO UPDATE SET requests = excluded.requests, hits = excluded.hits, \
         no_cache = excluded.no_cache, bytes = excluded.bytes, fetched_at = excluded.fetched_at",
        vec!["(?, ?, ?, ?, ?, ?, ?)"; rows.len()].join(", "),
    );
    let values = rows.iter().flat_map(|&(hour, kind)| {
        let CdnCounts { requests, hits, no_cache, bytes } = counts.get(&(hour, kind)).copied().unwrap_or_default();
        let kind: SqlValue = kind.db_value().into();
        [hour.into(), kind, requests.into(), hits.into(), no_cache.into(), bytes.into(), now.into()]
    });
    db.execute(sql_with(&sql, values)).await?;
    Ok(())
}

// --- Report ---

#[derive(Debug, Serialize)]
pub struct CdnBucket {
    pub start: i64,
    #[serde(flatten)]
    pub counts: CdnCounts,
}

/// Images delivered by the CDN and this server together.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Combined {
    /// The first hour counted here.
    pub since: i64,
    pub cdn_hits: i64,
    pub server_hits: i64,
    pub renders: i64,
}

/// Body of `GET /api/admin/stats/cdn`, if it is configured.
#[derive(Debug, Serialize)]
pub struct CdnReport {
    pub range: &'static str,
    pub bucket_secs: i64,
    /// When counts were last saved.
    pub fetched_at: Option<i64>,
    pub error: Option<LastError>,
    /// Older hours are still being fetched.
    pub backfilling: bool,
    /// The oldest hour with requests, whatever the range.
    pub since: Option<i64>,
    /// End of the newest hour fetched.
    pub until: Option<i64>,
    /// Hours of the range that were never fetched, between `since` and `until`.
    pub missing_hours: i64,
    pub totals: CdnCounts,
    pub buckets: Vec<CdnBucket>,
    pub by_kind: BTreeMap<&'static str, CdnCounts>,
    /// `None` if there is no hour to compare.
    pub combined: Option<Combined>,
}

impl CdnStats {
    /// What was saved, in the same buckets as the usage report.
    pub async fn report(&self, db: &impl ConnectionTrait, range: UsageRange, now: i64) -> Result<CdnReport, AppError> {
        // Read before the counts: once it is false, they are complete.
        let backfilling = self.backfilling.load(Ordering::SeqCst);
        let (bucket_secs, bucket_count) = range.buckets();
        let end = now - now.rem_euclid(bucket_secs) + bucket_secs;
        let start = end - bucket_secs * bucket_count as i64;

        let mut totals = CdnCounts::default();
        let mut buckets: Vec<CdnBucket> = (0..bucket_count as i64)
            .map(|i| CdnBucket { start: start + i * bucket_secs, counts: CdnCounts::default() })
            .collect();
        let mut by_kind: BTreeMap<_, _> =
            ImageType::ALL.into_iter().map(|kind| (kind.label(), CdnCounts::default())).collect();
        let sql = "SELECT (hour - ?1) / ?2 AS bucket, kind, SUM(requests) AS requests, SUM(hits) AS hits, \
                   SUM(no_cache) AS no_cache, SUM(bytes) AS bytes FROM usage_cdn \
                   WHERE hour >= ?1 AND hour < ?3 GROUP BY bucket, kind";
        for row in db.query_all(sql_with(sql, [start.into(), bucket_secs.into(), end.into()])).await? {
            let counts = CdnCounts {
                requests: row.try_get("", "requests")?,
                hits: row.try_get("", "hits")?,
                no_cache: row.try_get("", "no_cache")?,
                bytes: row.try_get("", "bytes")?,
            };
            totals += counts;
            buckets[row.try_get::<i64>("", "bucket")? as usize].counts += counts;
            let kind: String = row.try_get("", "kind")?;
            if let Some(kind) = ImageType::ALL.into_iter().find(|k| k.db_value() == kind) {
                *by_kind.entry(kind.label()).or_default() += counts;
            }
        }

        // Reads the whole table, which has at most 90 days of hours.
        let sql = "SELECT MAX(fetched_at) AS fetched_at, MIN(CASE WHEN requests > 0 THEN hour END) AS since, \
                   MAX(hour) AS newest FROM usage_cdn";
        let (fetched_at, since, until) = match db.query_one(sql_with(sql, [])).await? {
            Some(row) => (
                row.try_get("", "fetched_at")?,
                row.try_get::<Option<i64>>("", "since")?,
                row.try_get::<Option<i64>>("", "newest")?.map(|hour| hour + HOUR),
            ),
            None => (None, None, None),
        };
        let (mut missing_hours, mut combined) = (0, None);
        if let (Some(since), Some(until)) = (since, until) {
            let (from, to) = (since.max(start), until.min(end));
            missing_hours = ((to - from) / HOUR).max(0) - saved_hours(db, from, to).await?.len() as i64;
            combined = combine(db, from, to).await?;
        }

        let error = *self.last_error.lock().unwrap_or_else(PoisonError::into_inner);
        let range = range.as_str();
        Ok(CdnReport {
            range,
            bucket_secs,
            fetched_at,
            error,
            backfilling,
            since,
            until,
            missing_hours,
            totals,
            buckets,
            by_kind,
            combined,
        })
    }
}

/// Add up the hours that both sides know. A request that the CDN passed on is counted
/// by this server, as a hit or a render, so only the CDN's hits are added to those.
async fn combine(db: &impl ConnectionTrait, start: i64, end: i64) -> Result<Option<Combined>, AppError> {
    // Counting began some time within the server's first hour, so that is left out. An
    // hour in which the server counted nothing has no rows there.
    let sql = "SELECT MIN(c.hour) AS since, SUM(c.hits) AS cdn_hits, COALESCE(SUM(s.hits), 0) AS server_hits, \
               COALESCE(SUM(s.renders), 0) AS renders FROM \
               (SELECT hour, SUM(hits) AS hits FROM usage_cdn WHERE hour >= ?1 AND hour < ?2 \
                AND hour > (SELECT MIN(hour) FROM usage_images) GROUP BY hour) c \
               LEFT JOIN (SELECT hour, SUM(hits) AS hits, SUM(renders) AS renders FROM usage_images \
                WHERE hour >= ?1 AND hour < ?2 GROUP BY hour) s ON s.hour = c.hour";
    let Some(row) = db.query_one(sql_with(sql, [start.into(), end.into()])).await? else { return Ok(None) };
    let Some(since) = row.try_get("", "since")? else { return Ok(None) };
    Ok(Some(Combined {
        since,
        cdn_hits: row.try_get("", "cdn_hits")?,
        server_hits: row.try_get("", "server_hits")?,
        renders: row.try_get("", "renders")?,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-24 15:00 UTC
    const T: i64 = 1_798_124_400;

    #[test]
    fn runs_when_the_next_hour_is_complete() {
        assert_eq!(until_next_run(T), 900);
        assert_eq!(until_next_run(T + 899), 1);
        assert_eq!(until_next_run(T + 900), HOUR);
        assert_eq!(until_next_run(T + 1200), HOUR - 300);
    }

    #[test]
    fn earliest_hour_is_whole_and_within_both_limits() {
        assert_eq!(earliest_hour(T, DAY), T - 23 * HOUR);
        assert_eq!(earliest_hour(T + 1, DAY), T - 22 * HOUR);
        for not_older_than in [RETENTION_SECS + HOUR, 365 * DAY, i64::MAX] {
            assert_eq!(earliest_hour(T, not_older_than), T - RETENTION_SECS);
            assert_eq!(earliest_hour(T + 1, not_older_than), T - RETENTION_SECS + HOUR);
        }
    }

    #[test]
    fn windows_join_neighbours_up_to_the_limit() {
        let hours = |list: &[i64]| list.iter().map(|h| h * HOUR).collect::<Vec<_>>().into_iter();
        let result = |list, max| -> Vec<_> {
            windows(hours(list), max).into_iter().map(|(start, end)| (start / HOUR, end / HOUR)).collect()
        };
        assert_eq!(result(&[9, 8, 7, 6, 5], 2), [(8, 10), (6, 8), (5, 6)]);
        assert_eq!(result(&[9, 7, 6, 2], 24), [(9, 10), (6, 8), (2, 3)]);
        assert_eq!(result(&[], 24), []);
        assert_eq!(hours_back(5 * HOUR, 8 * HOUR).collect::<Vec<_>>(), [7 * HOUR, 6 * HOUR, 5 * HOUR]);
        assert_eq!(hours_back(HOUR, HOUR).count(), 0);
    }

    #[test]
    fn a_long_backfill_stays_below_the_rate_limit() {
        let requests = Duration::from_secs(300).as_secs().div_ceil(PAUSE.as_secs()) + 1;
        assert!(requests * (ImageType::ALL.len() as u64 + 1) < 300);
    }

    #[test]
    fn cache_statuses() {
        let of = |status| {
            let counts = CdnCounts::of_status(status, 3, 50);
            assert_eq!((counts.requests, counts.bytes), (3, 50));
            (counts.hits, counts.no_cache)
        };
        for status in ["hit", "stale", "updating"] {
            assert_eq!(of(Some(status)), (3, 0), "{status}");
        }
        for status in ["none", "unknown"] {
            assert_eq!(of(Some(status)), (0, 3), "{status}");
        }
        for status in ["miss", "expired", "revalidated", "bypass", "dynamic", "ignored", "new", ""] {
            assert_eq!(of(Some(status)), (0, 0), "{status}");
        }
        assert_eq!(of(None), (0, 0));
    }

    #[test]
    fn errors_are_classified_by_message_then_status() {
        use ErrorKind::*;
        let authz = json!({"code": "authz"});
        for (status, message, extensions, expected) in [
            (200, "Unauthorized", json!(null), Unauthorized),
            (400, "Authentication error", json!(null), Unauthorized),
            (403, "Invalid API Token", json!(null), Unauthorized),
            (401, "", json!(null), Unauthorized),
            (200, "Actor 'a' does not have permission 'com.cloudflare.api.account.zone.analytics.read' for zone 'z'", authz.clone(), NoPermission),
            (200, "something new", authz.clone(), NoPermission),
            (403, "", json!(null), NoPermission),
            (200, "Zone not found", authz.clone(), ZoneNotFound),
            (200, "zone 'z' does not have access to the field 'x'", authz.clone(), Unavailable),
            (200, "zone 'z' does not have access to the path", authz, Unavailable),
            (200, "rate limiter budget depleted, try again after 5 minutes", json!(null), RateLimited),
            (429, "", json!(null), RateLimited),
            (503, "", json!(null), Unreachable),
            (400, "syntax error", json!(null), Unexpected),
            (200, "cannot request a time range wider than 1d", json!({"code": "quota"}), Unexpected),
        ] {
            let failure = classify(StatusCode::from_u16(status).unwrap(), &[json!({"message": message, "extensions": extensions})]);
            assert_eq!((failure.kind, failure.too_old), (expected, false), "{status} {message}");
        }
        assert_eq!(classify(StatusCode::BAD_GATEWAY, &[]).kind, Unreachable);
        assert!(classify(StatusCode::OK, &[json!({"message": "cannot request data older than 12w6d, but 13w"})]).too_old);
    }

    #[test]
    fn log_messages_are_short_and_without_the_token() {
        let stats = CdnStats::new("zone".into(), "s3cret".into(), reqwest::Client::new());
        let message = stats.loggable(&Failure::unexpected(format!("s3cret {}", "é".repeat(999))));
        assert!(message.starts_with("[REDACTED] é"));
        assert_eq!(message.chars().count(), 300);
    }
}
