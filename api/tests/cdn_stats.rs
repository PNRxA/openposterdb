//! Statistics of the CDN: what is asked of Cloudflare, what is saved of its answers,
//! and what `GET /api/admin/stats/usage` makes of it.
//!
//! A local mock stands in for Cloudflare, so nothing touches the network.

mod common;

use std::collections::BTreeSet;
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use axum::Json;
use chrono::DateTime;
use openposterdb_api::cache::ImageType;
use openposterdb_api::services::cdn_stats::{CdnCounts, CdnReport, CdnStats, CombinedCounts, ErrorKind};
use openposterdb_api::services::usage::{self, Outcome, UsageRange};
use openposterdb_api::{build_app, AppState};
use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, Statement};
use serde_json::{json, Value};
use tokio::sync::Semaphore;
use tower::ServiceExt;

const HOUR: i64 = 3600;
const DAY: i64 = 86_400;
/// 2026-12-24 15:20 UTC
const NOW: i64 = 1_798_125_600;
/// End of the newest hour that is complete at [`NOW`].
const END: i64 = NOW - 20 * 60;
const TOKEN: &str = "cf-s3cret-token";
const ZONE: &str = "0123456789abcdef0123456789abcdef";

/// An hour, kind, cache status, number of requests and bytes.
type Traffic = (i64, &'static str, Value, i64, i64);

struct Mock {
    /// `None` leaves out the settings altogether.
    limits: Option<Value>,
    /// What Cloudflare enforces, in seconds.
    not_older_than: i64,
    traffic: Vec<Traffic>,
    /// Answers for requests of counts: the number of the request decides.
    fail: Box<dyn Fn(usize) -> Option<(u16, Value)> + Send>,
    /// An answer to everything.
    answer: Option<(u16, Value)>,
    requests: Vec<Value>,
    headers: Vec<HeaderMap>,
}

impl Mock {
    fn handle(&mut self, headers: HeaderMap, request: Value) -> (u16, Value) {
        self.headers.push(headers);
        self.requests.push(request.clone());
        if let Some(answer) = &self.answer {
            return answer.clone();
        }
        assert_eq!(request["variables"]["zoneTag"], ZONE);
        if request["query"].as_str().unwrap().contains("settings") {
            let settings = self.limits.as_ref().map(|limits| json!({"httpRequestsAdaptiveGroups": limits}));
            return (200, zones(json!([{"settings": settings}])));
        }
        if let Some(answer) = (self.fail)(self.windows().len()) {
            return answer;
        }
        let (start, end) = window(&request);
        if start < NOW - self.not_older_than {
            return (200, errors("cannot request data older than 12w6d, but it is", "quota"));
        }
        let max_duration = self.limits.as_ref().and_then(|l| l["maxDuration"].as_i64()).unwrap_or(DAY);
        assert!(end - start <= max_duration, "a window of {}s", end - start);
        let mut zone = json!({"poster": [], "logo": [], "backdrop": [], "episode": []});
        for (hour, kind, status, count, bytes) in &self.traffic {
            if (start..end).contains(hour) {
                zone[kind].as_array_mut().unwrap().push(json!({
                    "count": count,
                    "sum": {"edgeResponseBytes": bytes},
                    "dimensions": {"datetimeHour": rfc3339(*hour), "cacheStatus": status},
                }));
            }
        }
        (200, zones(json!([zone])))
    }

    /// The windows asked for, in hours before [`END`].
    fn windows(&self) -> Vec<(i64, i64)> {
        let counts = self.requests.iter().filter(|r| r["variables"]["start"].is_string());
        counts.map(window).map(|(start, end)| ((END - start) / HOUR, (END - end) / HOUR)).collect()
    }
}

fn zones(zones: Value) -> Value {
    json!({"data": {"viewer": {"zones": zones}}, "errors": null})
}

fn errors(message: &str, code: &str) -> Value {
    json!({"data": null, "errors": [{"message": message, "path": ["viewer", "zones", "0"], "extensions": {"code": code}}]})
}

fn window(request: &Value) -> (i64, i64) {
    let time = |name: &str| {
        DateTime::parse_from_rfc3339(request["variables"][name].as_str().unwrap()).unwrap().timestamp()
    };
    (time("start"), time("end"))
}

fn rfc3339(time: i64) -> String {
    DateTime::from_timestamp(time, 0).unwrap().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

fn limits(max_duration: i64, not_older_than: i64) -> Option<Value> {
    Some(json!({"enabled": true, "maxDuration": max_duration, "notOlderThan": not_older_than, "maxPageSize": 10_000}))
}

struct Cloudflare {
    mock: Arc<Mutex<Mock>>,
    /// Every request takes a permit for its answer.
    permits: Arc<Semaphore>,
    stats: Arc<CdnStats>,
    state: Arc<AppState>,
}

/// A Cloudflare that keeps two days, and the client for it.
async fn cloudflare() -> Cloudflare {
    let mock = Arc::new(Mutex::new(Mock {
        limits: limits(DAY, 2 * DAY),
        not_older_than: 2 * DAY,
        traffic: vec![],
        fail: Box::new(|_| None),
        answer: None,
        requests: vec![],
        headers: vec![],
    }));
    let permits = Arc::new(Semaphore::new(1000));
    let handler = {
        let (mock, permits) = (mock.clone(), permits.clone());
        move |headers: HeaderMap, Json(request): Json<Value>| async move {
            permits.acquire().await.unwrap().forget();
            let (status, body) = mock.lock().unwrap().handle(headers, request);
            (StatusCode::from_u16(status).unwrap(), Json(body))
        }
    };
    let app = axum::Router::new().route("/graphql", axum::routing::post(handler));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/graphql", listener.local_addr().unwrap());
    tokio::spawn(axum::serve(listener, app).into_future());
    let (_app, state) = common::setup_test_app().await;
    Cloudflare { mock, permits, stats: Arc::new(client(&endpoint)), state }
}

fn client(endpoint: &str) -> CdnStats {
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    CdnStats::new(ZONE.into(), TOKEN.into(), http).with_endpoint(endpoint)
}

impl Cloudflare {
    fn mock(&self) -> std::sync::MutexGuard<'_, Mock> {
        self.mock.lock().unwrap()
    }

    fn db(&self) -> &DatabaseConnection {
        &self.state.db
    }

    async fn run(&self) -> Result<(), ErrorKind> {
        self.stats.run(self.db(), NOW).await
    }

    /// Run, and return the windows that were asked for.
    async fn run_windows(&self) -> Vec<(i64, i64)> {
        self.mock().requests.clear();
        self.run().await.unwrap();
        self.mock().windows()
    }

    async fn report(&self, range: UsageRange) -> CdnReport {
        self.stats.report(self.db(), range, NOW).await.unwrap()
    }

    /// The hours saved, as hours before [`END`].
    async fn saved_hours(&self) -> BTreeSet<i64> {
        let sql = "SELECT DISTINCT hour FROM usage_cdn";
        let rows = self.db().query_all(Statement::from_string(DbBackend::Sqlite, sql)).await.unwrap();
        rows.iter().map(|r| (END - r.try_get::<i64>("", "hour").unwrap()) / HOUR).collect()
    }

    async fn delete_hours(&self, condition: &str) {
        self.db().execute_unprepared(&format!("DELETE FROM usage_cdn WHERE {condition}")).await.unwrap();
    }
}

async fn number(db: &DatabaseConnection, sql: &str) -> i64 {
    let row = db.query_one(Statement::from_string(DbBackend::Sqlite, sql)).await.unwrap().unwrap();
    row.try_get_by_index::<Option<i64>>(0).unwrap().unwrap_or_default()
}

fn counts(hits: i64, bytes: i64) -> CdnCounts {
    CdnCounts { hits, bytes }
}

// --- What is asked and saved ---

#[tokio::test]
async fn queries_filter_on_cdn_addresses_and_never_ask_for_paths() {
    let cf = cloudflare().await;
    cf.run().await.unwrap();
    // Not calls for images.
    cf.state.usage.flush(cf.db()).await.unwrap();
    assert_eq!(number(cf.db(), "SELECT COUNT(*) FROM usage_upstream").await, 0);

    let mock = cf.mock();
    assert_eq!(mock.requests.len(), 3);
    for headers in &mock.headers {
        assert_eq!(headers["authorization"], format!("Bearer {TOKEN}"));
    }
    for request in &mock.requests {
        let query = request["query"].as_str().unwrap();
        assert!(!request.to_string().contains(TOKEN));
        assert_eq!(query.matches('{').count(), query.matches('}').count());
        // The only use of a path is in the filters.
        assert_eq!(query.matches("Path").count(), query.matches("clientRequestPath_like: \"/c/%/").count());
        let groups = query.matches("httpRequestsAdaptiveGroups(").count();
        assert_eq!(groups, if query.contains("settings") { 0 } else { 4 });
        assert_eq!(query.matches("requestSource: \"eyeball\"").count(), groups);
        assert_eq!(query.matches("dimensions { datetimeHour cacheStatus }").count(), groups);
        assert_eq!(query.matches("dimensions").count(), groups);
        assert_eq!(query.matches("(limit: 1000, ").count(), groups);
        assert_eq!(query.matches("datetime_geq: $start, datetime_lt: $end").count(), groups);
        if groups > 0 {
            for kind in ["poster", "logo", "backdrop", "episode"] {
                let filter = format!("clientRequestPath_like: \"/c/%/{kind}-default/%\"");
                assert_eq!(query.matches(&filter).count(), 1, "{kind}");
            }
        }
    }
}

#[tokio::test]
async fn only_hits_are_saved_by_hour_and_kind() {
    let cf = cloudflare().await;
    let hour = END - HOUR;
    cf.mock().traffic = [
        ("hit", 10), ("stale", 20), ("updating", 40),
        // Not looked up in the cache, or sent on to the server.
        ("none", 100), ("unknown", 200),
        ("miss", 1000), ("expired", 1000), ("revalidated", 1000), ("bypass", 1000), ("dynamic", 1000), ("new", 1000),
    ]
    .into_iter()
    .map(|(status, count)| (hour, "poster", json!(status), count, count * 2))
    .chain([
        (hour, "poster", json!(null), 1000, 2000),
        (hour, "logo", json!("hit"), 3, 5),
        (hour - HOUR, "episode", json!("hit"), 7, 11),
        (hour - 2 * HOUR, "backdrop", json!("miss"), 9, 13),
    ])
    .collect();
    cf.run().await.unwrap();

    let report = cf.report(UsageRange::Day).await;
    assert_eq!(report.by_kind["poster"], counts(70, 140));
    assert_eq!(report.by_kind["logo"], counts(3, 5));
    assert_eq!(report.by_kind["backdrop"], counts(0, 0));
    assert_eq!(report.by_kind["episode"], counts(7, 11));
    assert_eq!(report.totals, counts(80, 156));
    let bucket = |time| report.buckets.iter().find(|b| b.start == time).unwrap().counts;
    assert_eq!(bucket(hour), counts(73, 145));
    assert_eq!(bucket(hour - HOUR), counts(7, 11));
    assert_eq!(report.buckets.last().unwrap().start, END);
    assert_eq!(report.since, Some(hour - HOUR), "not the hour with only a miss");
    // Nothing of the others is in the database either.
    assert_eq!(number(cf.db(), "SELECT SUM(hits) FROM usage_cdn").await, 80);
    assert_eq!(number(cf.db(), "SELECT SUM(bytes) FROM usage_cdn").await, 156);
    let columns = "SELECT COUNT(*) FROM pragma_table_info('usage_cdn') WHERE name NOT IN ('hour', 'kind', 'hits', 'bytes', 'fetched_at')";
    assert_eq!(number(cf.db(), columns).await, 0);
}

#[tokio::test]
async fn the_first_run_goes_back_as_far_as_cloudflare_does() {
    let cf = cloudflare().await;
    let day = 24;
    // 2 days before 15:20, an hour later, up to a whole hour: 17:00, which is 46 hours.
    assert_eq!(cf.run_windows().await, [(day, 0), (46, day)]);
    assert_eq!(cf.saved_hours().await, (1..=46).collect());
    // Hours without hits have rows too.
    assert_eq!(number(cf.db(), "SELECT COUNT(*) FROM usage_cdn WHERE hits = 0").await, 46 * 4);

    // Longer than we keep counts.
    cf.mock().limits = limits(31 * DAY, 365 * DAY);
    cf.mock().not_older_than = 365 * DAY;
    let windows = cf.run_windows().await;
    assert_eq!(windows[..3], [(24, 0), (70, 46), (94, 70)]);
    assert_eq!(windows.last().unwrap().0, 90 * 24 - 1);
    assert!(windows.iter().all(|(start, end)| start - end <= 24));
    assert_eq!(usage::delete_expired(cf.db(), NOW).await.unwrap(), 0, "fetched in vain");
    // Then there is only the last day to fetch.
    assert_eq!(cf.run_windows().await, [(24, 0)]);
}

#[tokio::test]
async fn backfilling_shows_until_the_run_ends() {
    let unreachable = (503, json!(null));
    let too_old = (200, errors("cannot request data older than 12w6d, but it is", "quota"));
    for (older, result) in [
        (None, Ok(())),
        (Some(unreachable), Err(ErrorKind::Unreachable)),
        (Some(too_old), Ok(())),
    ] {
        let cf = cloudflare().await;
        cf.mock().answer = Some((429, json!(null)));
        cf.run().await.unwrap_err();
        cf.mock().answer = None;
        cf.mock().fail = Box::new(move |request| older.clone().filter(|_| request == 2));
        cf.permits.forget_permits(1000);
        let (stats, db) = (cf.stats.clone(), cf.db().clone());
        let run = tokio::spawn(async move { stats.run(&db, NOW).await });
        let report = cf.report(UsageRange::Day).await;
        assert_eq!((report.backfilling, report.error.unwrap().kind), (false, ErrorKind::RateLimited));

        // The limits and the last day.
        cf.permits.add_permits(2);
        tokio::time::timeout(Duration::from_secs(20), async {
            while cf.saved_hours().await.is_empty() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        let report = cf.report(UsageRange::Day).await;
        assert!(report.backfilling && report.error.is_none(), "the earlier error is over");

        cf.permits.add_permits(1);
        assert_eq!(run.await.unwrap(), result);
        let report = cf.report(UsageRange::Day).await;
        assert_eq!((report.backfilling, report.error.map(|e| e.kind)), (false, result.err()));
    }
}

#[tokio::test]
async fn windows_are_no_longer_than_allowed() {
    let cf = cloudflare().await;
    // Not a number of whole hours.
    cf.mock().limits = limits(10 * HOUR + 1800, 30 * HOUR);
    assert_eq!(cf.run_windows().await, [(10, 0), (20, 10), (24, 20), (28, 24)]);
    cf.mock().limits = limits(HOUR, 3 * HOUR);
    assert_eq!(cf.run_windows().await, [(1, 0)]);
}

#[tokio::test]
async fn without_limits_only_a_day_is_asked_for() {
    for missing in [None, Some(json!(null)), Some(json!({"enabled": true}))] {
        let cf = cloudflare().await;
        cf.mock().limits = missing;
        assert_eq!(cf.run_windows().await, [(22, 0)]);
    }
}

#[tokio::test]
async fn fetching_again_replaces_the_counts() {
    let cf = cloudflare().await;
    cf.mock().traffic = vec![
        (END - HOUR, "poster", json!("hit"), 10, 100),
        (END - 2 * HOUR, "poster", json!("hit"), 5, 50),
    ];
    cf.run().await.unwrap();
    cf.run().await.unwrap();
    assert_eq!(cf.report(UsageRange::Day).await.totals, counts(15, 150));
    // Later counts, also lower ones or none.
    cf.mock().traffic = vec![(END - HOUR, "poster", json!("hit"), 8, 80)];
    cf.run().await.unwrap();
    assert_eq!(cf.report(UsageRange::Day).await.totals, counts(8, 80));
}

#[tokio::test]
async fn gaps_are_filled_newest_first() {
    let cf = cloudflare().await;
    cf.run().await.unwrap();
    let at = |h| END - h * HOUR;
    cf.delete_hours(&format!("hour IN ({}, {}, {}, {})", at(5), at(30), at(31), at(40))).await;
    assert_eq!(cf.run_windows().await, [(24, 0), (31, 29), (40, 39)]);
    assert_eq!(cf.saved_hours().await, (1..=46).collect());
}

#[tokio::test]
async fn hours_last_fetched_early_are_fetched_again() {
    let cf = cloudflare().await;
    cf.mock().traffic = vec![(END - HOUR, "poster", json!("hit"), 10, 100)];
    cf.run().await.unwrap();
    cf.mock().traffic = vec![(END - HOUR, "poster", json!("hit"), 12, 120)];
    cf.mock().limits = limits(DAY, 5 * DAY);
    cf.mock().requests.clear();
    cf.stats.run(cf.db(), NOW + 3 * DAY).await.unwrap();
    // Up to the last hour that was a day old in the first run.
    assert_eq!(cf.mock().windows(), [(-48, -72), (-24, -48), (0, -24), (23, 0)]);
    assert_eq!(cf.report(UsageRange::Day).await.totals, counts(12, 120));
}

#[tokio::test]
async fn old_hours_out_of_reach_are_no_error() {
    let cf = cloudflare().await;
    // It keeps less than it says.
    cf.mock().limits = limits(DAY, 6 * DAY);
    cf.mock().not_older_than = 2 * DAY + HOUR;
    assert_eq!(cf.run_windows().await, [(24, 0), (48, 24), (72, 48)]);
    assert_eq!(cf.saved_hours().await, (1..=48).collect());
    assert!(cf.report(UsageRange::Day).await.error.is_none());
    // But having nothing of the last day is.
    cf.mock().not_older_than = HOUR;
    assert_eq!(cf.run().await, Err(ErrorKind::Unexpected));
}

// --- Errors ---

#[tokio::test]
async fn every_kind_of_error() {
    let ok_with = |message, code| (200, errors(message, code));
    let rest = |status, code: i64, message: &str| (status, json!({"success": false, "errors": [{"code": code, "message": message}]}));
    let permission = "Actor 'com.cloudflare.api.token.1' does not have permission \
                      'com.cloudflare.api.account.zone.analytics.read' for zone '0123'";
    let cases = [
        (ok_with("Unauthorized", "authn"), "unauthorized"),
        (rest(401, 10000, "Authentication error"), "unauthorized"),
        (rest(400, 10000, "Authentication error"), "unauthorized"),
        (rest(403, 1000, "Invalid API Token"), "unauthorized"),
        (ok_with(permission, "authz"), "no_permission"),
        (ok_with("Zone not found", "authz"), "zone_not_found"),
        ((200, zones(json!([]))), "zone_not_found"),
        (ok_with("zone '0123' does not have access to the field 'cacheStatus'", "authz"), "unavailable"),
        (ok_with("zone '0123' does not have access to the path", "authz"), "unavailable"),
        ((200, zones(json!([{"settings": {"httpRequestsAdaptiveGroups": {"enabled": false}}}]))), "unavailable"),
        (ok_with("rate limiter budget depleted, try again after 5 minutes", "budget"), "rate_limited"),
        ((429, json!(null)), "rate_limited"),
        ((503, json!("down")), "unreachable"),
        (ok_with("cannot request a time range wider than 1d", "quota"), "unexpected"),
        ((200, json!({"data": null})), "unexpected"),
        ((200, json!("hello")), "unexpected"),
    ];
    let cf = cloudflare().await;
    for (answer, kind) in cases {
        cf.mock().answer = Some(answer.clone());
        cf.run().await.unwrap_err();
        let report = serde_json::to_value(cf.report(UsageRange::Week).await).unwrap();
        assert_eq!(report["error"], json!({"kind": kind, "at": NOW}), "{answer:?}");
        assert_eq!(report["fetched_at"], json!(null));
    }
    assert_eq!(cf.saved_hours().await.len(), 0);

    // Nobody answers.
    assert_eq!(client("http://127.0.0.1:1/graphql").run(cf.db(), NOW).await, Err(ErrorKind::Unreachable));
}

#[tokio::test]
async fn an_error_beside_data_is_an_error() {
    let cf = cloudflare().await;
    cf.mock().fail = Box::new(|_| {
        let mut body = zones(json!([{"poster": [], "logo": [], "backdrop": [], "episode": null}]));
        body["errors"] = json!([{"message": "rate limiter budget depleted, try again after 5 minutes"}]);
        Some((200, body))
    });
    assert_eq!(cf.run().await, Err(ErrorKind::RateLimited));
    assert_eq!(cf.saved_hours().await.len(), 0);
}

#[tokio::test]
async fn what_was_saved_before_an_error_is_kept_and_success_clears_it() {
    let cf = cloudflare().await;
    cf.mock().limits = limits(DAY, 4 * DAY);
    cf.mock().not_older_than = 4 * DAY;
    cf.mock().traffic = vec![(END - HOUR, "poster", json!("hit"), 10, 100)];
    cf.mock().fail = Box::new(|request| if request == 3 { Some((503, json!(null))) } else { None });
    assert_eq!(cf.run().await, Err(ErrorKind::Unreachable));
    assert_eq!(cf.saved_hours().await, (1..=48).collect());
    let report = cf.report(UsageRange::Day).await;
    assert_eq!((report.fetched_at, report.until, report.totals.hits), (Some(NOW), Some(END), 10));
    assert_eq!(report.error.unwrap().kind, ErrorKind::Unreachable);

    // The next run goes on from there.
    cf.mock().fail = Box::new(|_| None);
    assert_eq!(cf.run_windows().await, [(24, 0), (72, 48), (94, 72)]);
    assert!(cf.report(UsageRange::Day).await.error.is_none());
}

#[tokio::test]
async fn doubtful_answers_are_not_saved() {
    let row = |hour: i64| json!({"count": 1, "sum": {"edgeResponseBytes": 1}, "dimensions": {"datetimeHour": rfc3339(hour), "cacheStatus": "hit"}});
    let cf = cloudflare().await;
    for (posters, max_page_size) in [
        // There may be more rows than those.
        (json!(vec![row(END - HOUR); 1000]), 10_000),
        (json!(vec![row(END - HOUR); 50]), 50),
        // Not what was asked for.
        (json!([row(END)]), 10_000),
        (json!([row(END - HOUR + 60)]), 10_000),
        (json!(null), 10_000),
        (json!([{"count": "many"}]), 10_000),
    ] {
        cf.mock().limits.as_mut().unwrap()["maxPageSize"] = max_page_size.into();
        cf.mock().fail = Box::new(move |_| {
            Some((200, zones(json!([{"poster": posters, "logo": [], "backdrop": [], "episode": []}]))))
        });
        assert_eq!(cf.run().await, Err(ErrorKind::Unexpected));
        assert_eq!(cf.saved_hours().await.len(), 0);
        let limit = format!("(limit: {}, ", max_page_size.min(1000));
        assert_eq!(cf.mock().requests.last().unwrap()["query"].as_str().unwrap().matches(&limit).count(), 4);
    }
    // A missing kind isn't one without requests.
    cf.mock().fail = Box::new(|_| Some((200, zones(json!([{"poster": [], "logo": [], "backdrop": []}])))));
    assert_eq!(cf.run().await, Err(ErrorKind::Unexpected));
    assert_eq!(cf.saved_hours().await.len(), 0);

    // One row less than the limit is all of them.
    cf.mock().fail = Box::new(move |_| {
        Some((200, zones(json!([{"poster": vec![row(END - HOUR); 999], "logo": [], "backdrop": [], "episode": []}]))))
    });
    cf.mock().limits = limits(DAY, 23 * HOUR);
    cf.run().await.unwrap();
    assert_eq!(cf.report(UsageRange::Day).await.totals.hits, 999);
}

/// Collects what is logged.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn the_token_is_never_logged() {
    let log = Log::default();
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    // With only one dispatcher, tracing caches whether a call site is wanted from whichever
    // thread reaches it first, which may be another test's. So keep a second one alive.
    let _other = tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default());

    let cf = cloudflare().await;
    cf.run().await.unwrap();
    // Should Cloudflare ever repeat it.
    cf.mock().answer = Some((400, errors(&format!("unusual {TOKEN} {}", "x".repeat(5000)), "x")));
    cf.run().await.unwrap_err();
    client("http://127.0.0.1:1/graphql").run(cf.db(), NOW).await.unwrap_err();
    let mut config = cf.state.config.clone();
    config.cloudflare_analytics_token = Some(TOKEN.into());
    assert!(CdnStats::from_config(&config, reqwest::Client::new()).is_none());
    tracing::info!("{config:?}");

    let log = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    assert!(log.contains("unusual [REDACTED] xxx") && log.contains("Unreachable"), "{log}");
    assert!(log.contains("CLOUDFLARE_ZONE_ID is not set"), "{log}");
    assert!(!log.contains(TOKEN));
    assert!(!log.contains(&"x".repeat(400)));
}

// --- The report ---

#[tokio::test]
async fn hours_never_fetched_are_told_from_those_without_hits() {
    let cf = cloudflare().await;
    let empty = cf.report(UsageRange::Week).await;
    assert_eq!((empty.since, empty.until, empty.fetched_at, empty.missing_hours), (None, None, None, 0));
    assert!(empty.combined.is_none());

    let at = |h| END - h * HOUR;
    cf.run().await.unwrap();
    cf.mock().traffic = vec![(at(22), "logo", json!("miss"), 1, 1)];
    cf.run().await.unwrap();
    let report = cf.report(UsageRange::Week).await;
    assert_eq!((report.since, report.until, report.missing_hours), (None, Some(END), 0), "no hits yet");
    cf.mock().traffic = vec![(at(20), "logo", json!("hit"), 1, 1), (at(2), "logo", json!("hit"), 1, 1)];
    cf.run().await.unwrap();
    cf.delete_hours(&format!("hour IN ({}, {}, {})", at(40), at(10), at(1))).await;
    let report = cf.report(UsageRange::Week).await;
    // Not the hour before the first hits, nor the one that is the newest.
    assert_eq!((report.since, report.until, report.missing_hours), (Some(at(20)), Some(at(1)), 1));
    // The hour of 15:00 is in the range but not over, so it isn't missing either.
    let day = cf.report(UsageRange::Day).await;
    assert_eq!((day.missing_hours, day.since), (1, Some(at(20))));

    cf.delete_hours(&format!("hour <= {}", at(3))).await;
    assert_eq!(cf.report(UsageRange::Week).await.missing_hours, 0);
}

#[tokio::test]
async fn the_combined_counts_are_of_hours_both_sides_know() {
    let cf = cloudflare().await;
    let at = |h| END - h * HOUR;
    let record_kind = |hour, kind, outcome, times| {
        for _ in 0..times {
            cf.state.usage.record_at(hour, kind, outcome, None);
        }
    };
    let record = |hour, outcome, times| record_kind(hour, ImageType::Poster, outcome, times);
    let sums = |cdn_hits, server_hits, renders| CombinedCounts { cdn_hits, server_hits, renders };
    // The CDN is used since 30 hours ago; counted here since 10 hours ago.
    cf.mock().traffic = [30, 10, 9, 5, 2]
        .into_iter()
        .flat_map(|h| [(at(h), "poster", json!("hit"), 100, 1), (at(h), "logo", json!("miss"), 7, 1), (at(h), "logo", json!("none"), 9, 1)])
        .collect();
    cf.run().await.unwrap();
    assert!(cf.report(UsageRange::Week).await.combined.is_none(), "nothing counted here");

    record(at(10), Outcome::Render, 1);
    cf.state.usage.flush(cf.db()).await.unwrap();
    // The first hour here is partial, all the others count, also those without requests.
    let combined = cf.report(UsageRange::Week).await.combined.unwrap();
    assert_eq!((combined.since, combined.totals), (at(9), sums(300, 0, 0)));

    record(at(9), Outcome::Hit, 4);
    record(at(9), Outcome::Render, 3);
    record(at(5), Outcome::Hit, 5);
    record(at(2), Outcome::Hit, 1);
    record_kind(at(2), ImageType::Logo, Outcome::Hit, 2);
    record_kind(at(2), ImageType::Episode, Outcome::Render, 8);
    for outcome in [Outcome::Redirect, Outcome::ClientError, Outcome::ServerError, Outcome::BackgroundRender] {
        record(at(9), outcome, 1);
    }
    // Not fetched yet.
    record(END, Outcome::Render, 6);
    cf.state.usage.flush(cf.db()).await.unwrap();
    cf.delete_hours(&format!("hour = {}", at(5))).await;
    let combined = cf.report(UsageRange::Week).await.combined.unwrap();
    assert_eq!((combined.since, combined.totals), (at(9), sums(200, 7, 11)), "misses are not added");
    let kinds = [
        ("backdrop", sums(0, 0, 0)), ("episode", sums(0, 0, 8)), ("logo", sums(0, 2, 0)), ("poster", sums(200, 5, 3)),
    ];
    assert_eq!(combined.by_kind.into_iter().collect::<Vec<_>>(), kinds);

    // Counted here for longer than the CDN is used.
    cf.state.usage.record_at(at(45), ImageType::Poster, Outcome::Render, None);
    cf.state.usage.record_at(at(31), ImageType::Poster, Outcome::Render, None);
    cf.state.usage.flush(cf.db()).await.unwrap();
    assert_eq!(cf.report(UsageRange::Week).await.combined.unwrap().since, at(30));
    // The range ends the comparison too.
    let day = cf.report(UsageRange::Day).await;
    assert_eq!(day.combined.unwrap().since, day.buckets[0].start);
}

#[tokio::test]
async fn old_counts_are_deleted() {
    let cf = cloudflare().await;
    cf.run().await.unwrap();
    assert_eq!(usage::delete_expired(cf.db(), NOW).await.unwrap(), 0);
    // The oldest hour, of 4 kinds.
    let now = END - 46 * HOUR + usage::RETENTION_SECS + 1;
    assert_eq!(usage::delete_expired(cf.db(), now).await.unwrap(), 4);
    assert_eq!(cf.saved_hours().await, (1..=45).collect());
}

// --- The endpoint ---

async fn get(app: &axum::Router, uri: &str, token: Option<&str>) -> (StatusCode, Value) {
    let mut req = Request::builder().uri(uri);
    if let Some(token) = token {
        req = req.header("authorization", format!("Bearer {token}"));
    }
    let res = app.clone().oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
    let status = res.status();
    let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap_or_default())
}

const URI: &str = "/api/admin/stats/usage";

impl Cloudflare {
    /// The app with access to Cloudflare configured, and the token of an admin.
    async fn app(&self) -> (axum::Router, String) {
        let mut state = (*self.state).clone();
        state.cdn_stats = Some(self.stats.clone());
        state.config.cloudflare_zone_id = Some(ZONE.into());
        state.config.cloudflare_analytics_token = Some(TOKEN.into());
        let app = build_app(Arc::new(state));
        let token = common::setup_admin(&app).await;
        (app, token)
    }
}

#[tokio::test]
async fn unconfigured() {
    let (app, state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;
    // Also if there are counts from when it was configured.
    let insert = "INSERT INTO usage_cdn VALUES (unixepoch() / 3600 * 3600, 'p', 5, 5, 1)";
    state.db.execute_unprepared(insert).await.unwrap();
    let (status, body) = get(&app, URI, Some(&token)).await;
    assert_eq!((status, body.get("cdn")), (StatusCode::OK, Some(&json!(null))));

    let mut config = state.config.clone();
    let mut configured = |zone: Option<&str>, token: Option<&str>| {
        config.cloudflare_zone_id = zone.map(Into::into);
        config.cloudflare_analytics_token = token.map(Into::into);
        CdnStats::from_config(&config, reqwest::Client::new()).is_some()
    };
    assert!(!configured(None, None));
    assert!(!configured(Some(ZONE), None));
    assert!(!configured(None, Some(TOKEN)));
    assert!(configured(Some(ZONE), Some(TOKEN)));
}

#[tokio::test]
async fn endpoint_shows_what_was_saved_without_asking_cloudflare() {
    let cf = cloudflare().await;
    let (app, token) = cf.app().await;
    let zeros = json!({"hits": 0, "bytes": 0});
    for range in ["24h", "7d", "30d", "90d"] {
        let (status, mut body) = get(&app, &format!("{URI}?range={range}"), Some(&token)).await;
        assert_eq!((status, &body["range"]), (StatusCode::OK, &json!(range)));
        let buckets = body["cdn"].as_object_mut().unwrap().remove("buckets").unwrap();
        let expected: Vec<_> = body["buckets"]
            .as_array()
            .unwrap()
            .iter()
            .map(|bucket| json!({"start": bucket["start"], "hits": 0, "bytes": 0}))
            .collect();
        assert_eq!(buckets, json!(expected));
        assert_eq!(
            body["cdn"],
            json!({
                "fetched_at": null, "error": null, "backfilling": false, "since": null, "until": null,
                "missing_hours": 0, "totals": zeros,
                "by_kind": {"poster": zeros, "logo": zeros, "backdrop": zeros, "episode": zeros}, "combined": null
            })
        );
    }
    assert_eq!(cf.mock().requests.len(), 0);

    // An error shows with its kind only.
    cf.mock().answer = Some((200, errors(&format!("Zone not found {TOKEN}"), "authz")));
    cf.run().await.unwrap_err();
    let (_, body) = get(&app, URI, Some(&token)).await;
    assert_eq!(body["cdn"]["error"], json!({"kind": "zone_not_found", "at": NOW}));
    let settings = get(&app, "/api/admin/settings", Some(&token)).await.1;
    let stats = get(&app, "/api/admin/stats", Some(&token)).await.1;
    for body in [body, settings, stats] {
        assert!(!body.to_string().contains(TOKEN) && !body.to_string().contains(ZONE));
    }
}

#[tokio::test]
async fn the_servers_own_counts_stay_as_they_are() {
    let cf = cloudflare().await;
    let (app, token) = cf.app().await;
    // The endpoint uses the real time, but whole days ago is in the range whatever it is.
    let now = chrono::Utc::now().timestamp();
    let hour = now - now % HOUR - DAY;
    for (time, outcome) in [(hour - HOUR, Outcome::Hit), (hour, Outcome::Render), (hour, Outcome::Redirect)] {
        cf.state.usage.record_at(time, ImageType::Poster, outcome, None);
    }
    cf.state.usage.flush(cf.db()).await.unwrap();
    let (_, mut before) = get(&app, URI, Some(&token)).await;
    assert_eq!(before["cdn"]["totals"]["hits"], 0);

    cf.mock().traffic = vec![
        (hour, "poster", json!("hit"), 100, 1000),
        (hour, "logo", json!("stale"), 10, 200),
        (hour, "poster", json!("miss"), 7, 70),
        (hour, "poster", json!("none"), 9, 90),
    ];
    cf.mock().not_older_than = i64::MAX / 2;
    cf.stats.run(cf.db(), now).await.unwrap();
    let (_, mut after) = get(&app, URI, Some(&token)).await;
    let cdn = after.as_object_mut().unwrap().remove("cdn").unwrap();
    before.as_object_mut().unwrap().remove("cdn");
    assert_eq!(after, before);
    assert_eq!(after["totals"]["requests"], 3);

    assert_eq!(cdn["totals"], json!({"hits": 110, "bytes": 1200}));
    assert_eq!(cdn["by_kind"]["poster"], json!({"hits": 100, "bytes": 1000}));
    let zeros = json!({"cdn_hits": 0, "server_hits": 0, "renders": 0});
    assert_eq!(
        cdn["combined"],
        json!({
            "since": hour, "cdn_hits": 110, "server_hits": 0, "renders": 1,
            "by_kind": {
                "poster": {"cdn_hits": 100, "server_hits": 0, "renders": 1},
                "logo": {"cdn_hits": 10, "server_hits": 0, "renders": 0},
                "backdrop": zeros, "episode": zeros
            }
        })
    );
}

#[tokio::test]
async fn fetching_starts_at_once() {
    let cf = cloudflare().await;
    // The mock takes its own time for the real one.
    cf.mock().not_older_than = i64::MAX / 2;
    let (stats, db) = (cf.stats.clone(), cf.db().clone());
    let task = tokio::spawn(async move { stats.keep_current(&db).await });
    tokio::time::timeout(Duration::from_secs(20), async {
        while number(cf.db(), "SELECT COUNT(DISTINCT hour) FROM usage_cdn").await < 40 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    // Then it waits.
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(cf.mock().requests.len(), 3);
    assert!(!task.is_finished());
    task.abort();
}
