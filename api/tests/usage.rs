//! Counting of requests, renders and upstream calls: that each is counted once, by the
//! right outcome and hour, that a flush loses and doubles nothing, and what
//! `GET /api/admin/stats/usage` makes of it.
//!
//! Titles and their artwork are pre-seeded or come from a local mock, so nothing
//! touches the network.

mod common;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::response::IntoResponse;
use openposterdb_api::cache::{self, AvailableRatingsEntry, ImageType};
use openposterdb_api::error::AppError;
use openposterdb_api::id::{MediaType, ResolvedId};
use openposterdb_api::services::db::{self, ImageSize};
use openposterdb_api::services::image_download::ImageDownloadLimits;
use openposterdb_api::services::tmdb::TmdbClient;
use openposterdb_api::services::trakt::TraktClient;
use openposterdb_api::handlers::{image::ImageQuery, used_settings::used_settings};
use openposterdb_api::services::setting_pairs;
use openposterdb_api::services::usage::{self, CountedClient, Outcome, SettingOrigin, Usage, UsageRange, FREE_KEY_ID};
use openposterdb_api::{build_app, AppState, SCHEMA_SQL};
use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, SqlxSqliteConnector, Statement, TransactionTrait};
use serde_json::{json, Value};
use tower::ServiceExt;

const HOUR: i64 = 3600;
const DAY: i64 = 86_400;
/// 2026-12-24 15:20 UTC
const NOW: i64 = 1_798_125_600;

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

/// The result of a query for one number.
async fn number(db: &DatabaseConnection, sql: &str) -> i64 {
    let row = db.query_one(Statement::from_string(DbBackend::Sqlite, sql)).await.unwrap().unwrap();
    row.try_get_by_index::<Option<i64>>(0).unwrap().unwrap_or_default()
}

async fn file_db() -> (DatabaseConnection, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let pool = common::file_backed_pool(&dir).await;
    (SqlxSqliteConnector::from_sqlx_sqlite_pool(pool), dir)
}

// --- Flushing ---

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn counting_during_flushes_loses_and_doubles_nothing() {
    const TASKS: i64 = 8;
    const EACH: i64 = 20_000;
    let (db, _dir) = file_db().await;
    let usage = Arc::new(Usage::default());

    let tasks: Vec<_> = (0..TASKS)
        .map(|_| {
            let usage = usage.clone();
            tokio::spawn(async move {
                for i in 0..EACH {
                    usage.record(ImageType::Poster, Outcome::Hit, Some(1));
                    usage.upstream_call("tmdb");
                    if i % 100 == 0 {
                        tokio::task::yield_now().await;
                    }
                }
            })
        })
        .collect();
    let mut flushes = 0;
    while tasks.iter().any(|t| !t.is_finished()) {
        let (a, b) = tokio::join!(usage.flush(&db), usage.flush(&db));
        a.and(b).unwrap();
        flushes += 1;
    }
    usage.flush(&db).await.unwrap();

    assert!(flushes > 1, "no flush ran during the counting");
    assert_eq!(number(&db, "SELECT SUM(hits) FROM usage_images").await, TASKS * EACH);
    assert_eq!(number(&db, "SELECT SUM(requests) FROM usage_api_keys").await, TASKS * EACH);
    assert_eq!(number(&db, "SELECT SUM(calls) FROM usage_upstream").await, TASKS * EACH);
}

#[tokio::test]
async fn a_failed_flush_saves_nothing_and_is_made_up_for() {
    let (_app, state) = common::setup_test_app().await;
    let (db, usage) = (&state.db, &state.usage);
    usage.record_at(NOW, ImageType::Logo, Outcome::Render, Some(5));
    usage.upstream_call("tmdb");
    // The images are written before this table is missed.
    db.execute_unprepared("DROP TABLE usage_upstream").await.unwrap();
    for _ in 0..2 {
        assert!(usage.flush(db).await.is_err());
        assert_eq!(number(db, "SELECT COUNT(*) FROM usage_images").await, 0);
    }
    usage.record_at(NOW, ImageType::Logo, Outcome::Render, Some(5));
    usage.record_at(NOW + HOUR, ImageType::Logo, Outcome::Render, None);

    for sql in SCHEMA_SQL {
        db.execute_unprepared(sql).await.unwrap();
    }
    for _ in 0..2 {
        usage.flush(db).await.unwrap();
        assert_eq!(number(db, &format!("SELECT renders FROM usage_images WHERE hour <= {NOW}")).await, 2);
        assert_eq!(number(db, &format!("SELECT renders FROM usage_images WHERE hour > {NOW}")).await, 1);
        assert_eq!(number(db, "SELECT requests FROM usage_api_keys").await, 2);
        assert_eq!(number(db, "SELECT calls FROM usage_upstream").await, 1);
    }
}

#[tokio::test]
async fn a_flush_waits_for_another_writer() {
    let (db, _dir) = file_db().await;
    let usage = Usage::default();
    usage.record(ImageType::Poster, Outcome::Hit, None);
    let txn = db.begin().await.unwrap();
    txn.execute_unprepared("DELETE FROM global_settings").await.unwrap();
    let holder = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        txn.commit().await.unwrap();
    });
    usage.flush(&db).await.unwrap();
    assert!(holder.is_finished());
}

#[tokio::test]
async fn counts_belong_to_the_hour_they_happened_in() {
    let (_app, state) = common::setup_test_app().await;
    let hour = NOW - NOW % HOUR;
    for time in [hour - 1, hour, hour, hour + HOUR - 1, hour + HOUR] {
        state.usage.record_at(time, ImageType::Poster, Outcome::Hit, Some(FREE_KEY_ID));
    }
    state.usage.flush(&state.db).await.unwrap();
    for (start, hits) in [(hour - HOUR, 1), (hour, 3), (hour + HOUR, 1)] {
        for (table, column) in [("usage_images", "hits"), ("usage_api_keys", "requests")] {
            assert_eq!(number(&state.db, &format!("SELECT {column} FROM {table} WHERE hour = {start}")).await, hits);
        }
    }
    assert_eq!(number(&state.db, "SELECT COUNT(*) FROM usage_images").await, 3);
}

#[tokio::test]
async fn many_rows_fit_in_one_flush() {
    let (_app, state) = common::setup_test_app().await;
    for id in 1..=1201 {
        state.usage.record_at(NOW, ImageType::Poster, Outcome::Hit, Some(id));
    }
    state.usage.flush(&state.db).await.unwrap();
    assert_eq!(number(&state.db, "SELECT COUNT(*) FROM usage_api_keys WHERE requests = 1").await, 1201);
}

#[tokio::test]
async fn only_counts_past_retention_are_deleted() {
    let (_app, state) = common::setup_test_app().await;
    let hour = NOW - NOW % HOUR;
    let longest = usage::report(&state.db, UsageRange::Quarter, NOW).await.unwrap().buckets[0].start;
    for time in [hour - usage::RETENTION_SECS - HOUR, longest, NOW] {
        state.usage.record_at(time, ImageType::Poster, Outcome::Hit, Some(1));
    }
    state.usage.flush(&state.db).await.unwrap();
    let insert = format!("INSERT INTO usage_upstream (hour, service, calls) VALUES ({}, 'tmdb', 1)", hour - 91 * DAY);
    state.db.execute_unprepared(&insert).await.unwrap();

    assert_eq!(usage::delete_expired(&state.db, NOW).await.unwrap(), 3);
    assert_eq!(usage::delete_expired(&state.db, NOW).await.unwrap(), 0);
    let report = usage::report(&state.db, UsageRange::Quarter, NOW).await.unwrap();
    assert_eq!((report.totals.hits, report.tracking_since), (2, Some(longest)));
}

// --- Outcomes of requests ---

const ID: &str = "tt7777777";

struct Server {
    app: axum::Router,
    state: Arc<AppState>,
    _dir: tempfile::TempDir,
}

/// The app with the free key on, and [`ID`] ready to be rendered as a poster.
async fn server(enable_cdn_redirects: bool) -> Server {
    server_with(common::TestAppOptions { enable_cdn_redirects, disable_fanart: true, ..Default::default() }).await
}

async fn server_with(options: common::TestAppOptions) -> Server {
    let dir = tempfile::tempdir().unwrap();
    let (app, state) = common::setup_test_app_with_options(common::TestAppOptions {
        cache_dir_override: Some(dir.path().to_string_lossy().into_owned()),
        free_key_enabled: Some(true),
        ..options
    })
    .await;
    let resolved = ResolvedId {
        imdb_id: Some(ID.into()),
        tmdb_id: 777_777,
        tvdb_id: None,
        media_type: MediaType::Movie,
        poster_path: Some("/base.jpg".into()),
        release_date: None,
        episode: None,
    };
    state.id_cache.insert(format!("imdb/{ID}"), resolved.clone()).await;
    // A title without artwork.
    state.id_cache.insert("imdb/tt404".into(), ResolvedId { poster_path: None, ..resolved.clone() }).await;
    // One whose artwork is broken.
    state.id_cache.insert("imdb/tt500".into(), ResolvedId { poster_path: Some("/broken.jpg".into()), ..resolved }).await;
    let base = |path| cache::base_poster_path(&state.config.cache_dir, path, ImageSize::Medium.tmdb_size()).unwrap();
    cache::write(&base("/base.jpg"), &jpeg()).await.unwrap();
    cache::write(&base("/broken.jpg"), b"not an image").await.unwrap();
    Server { app, state, _dir: dir }
}

fn jpeg() -> Vec<u8> {
    let img = image::RgbImage::from_pixel(200, 300, image::Rgb([200, 30, 30]));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img).write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
    out.into_inner()
}

/// No ratings, so that no provider is asked.
fn poster(key: &str, id: &str) -> String {
    format!("/{key}/imdb/poster-default/{id}.jpg?ratings_limit=0")
}

const FREE: &str = "t0-free-rpdb";

impl Server {
    /// Everything counted so far.
    async fn report(&self) -> Value {
        self.state.usage.flush(&self.state.db).await.unwrap();
        let now = chrono::Utc::now().timestamp();
        serde_json::to_value(usage::report(&self.state.db, UsageRange::Week, now).await.unwrap()).unwrap()
    }

    /// The nonzero totals.
    async fn totals(&self) -> Value {
        let mut totals = self.report().await["totals"].take();
        totals.as_object_mut().unwrap().retain(|_, n| n != 0);
        totals
    }

    async fn background_work(&self) {
        while self.state.refresh_locks.iter().next().is_some() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    async fn status(&self, uri: &str) -> u16 {
        get(&self.app, uri, None).await.0.as_u16()
    }

    async fn create_key(&self, token: &str, name: &str) -> (i32, String) {
        let req = Request::post("/api/keys")
            .header("content-type", "application/json")
            .header("authorization", format!("Bearer {token}"))
            .body(Body::from(json!({ "name": name }).to_string()))
            .unwrap();
        let res = self.app.clone().oneshot(req).await.unwrap();
        let body: Value = serde_json::from_slice(&axum::body::to_bytes(res.into_body(), 9999).await.unwrap()).unwrap();
        (body["id"].as_i64().unwrap() as i32, body["key"].as_str().unwrap().to_string())
    }
}

#[tokio::test]
async fn a_render_then_hits_from_memory_and_disk() {
    let s = server(false).await;
    assert_eq!(s.status(&poster(FREE, ID)).await, 200);
    assert_eq!(s.totals().await, json!({"requests": 1, "renders": 1}));
    assert_eq!(s.status(&poster(FREE, ID)).await, 200);
    s.state.image_mem_cache.invalidate_all();
    s.state.image_inflight.invalidate_all();
    assert_eq!(s.status(&poster(FREE, ID)).await, 200);
    let report = s.report().await;
    assert_eq!(report["totals"]["hits"], 2);
    assert_eq!(report["totals"]["renders"], 1);
    assert_eq!(report["by_kind"]["poster"], report["totals"]);
    assert_eq!(report["by_kind"]["logo"]["requests"], 0);
    assert_eq!(report["api_keys"], json!([{"id": 0, "name": "Free key", "requests": 3}]));
}

/// The memory cache may have dropped the image, but it is still at hand.
#[tokio::test]
async fn an_image_just_rendered_for_another_request_is_a_hit() {
    let s = server(false).await;
    s.status(&poster(FREE, ID)).await;
    s.state.image_mem_cache.invalidate_all();
    std::fs::remove_dir_all(format!("{}/posters", s.state.config.cache_dir)).unwrap();
    assert_eq!(s.status(&poster(FREE, ID)).await, 200);
    assert_eq!(s.totals().await, json!({"requests": 2, "hits": 1, "renders": 1}));
}

#[tokio::test]
async fn requests_that_wait_for_the_same_render_are_renders() {
    let s = server(false).await;
    let held = s.state.render_semaphore.acquire_many(4).await.unwrap();
    let uri = poster(FREE, ID);
    let requests = async { tokio::join!(s.status(&uri), s.status(&uri), s.status(&uri)) };
    let release = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        drop(held);
    };
    assert_eq!(tokio::join!(requests, release).0, (200, 200, 200));
    assert_eq!(s.totals().await, json!({"requests": 3, "renders": 3}));
}

#[tokio::test]
async fn errors_are_counted_by_class() {
    let s = server(false).await;
    assert_eq!(s.status(&poster(FREE, "tt404")).await, 404);
    assert_eq!(s.status(&poster(FREE, "tt500")).await, 500);
    assert_eq!(s.status(&format!("/{FREE}/imdb/logo-default/x.png?imageSize=huge")).await, 400);
    // Refused before the handler runs.
    assert_eq!(s.status(&format!("/{FREE}/imdb/episode-default/x.jpg?ratings_limit=many")).await, 400);
    assert_eq!(s.status(&format!("/{FREE}/imdb/backdrop-default/x.jpg?lang=!")).await, 400);

    let report = s.report().await;
    assert_eq!(s.totals().await, json!({"requests": 5, "client_errors": 4, "server_errors": 1}));
    for kind in ["logo", "episode", "backdrop"] {
        assert_eq!(report["by_kind"][kind]["client_errors"], 1, "{kind}");
    }
}

#[tokio::test]
async fn unknown_keys_and_hashes_get_no_rows_of_their_own() {
    let s = server(true).await;
    for i in 0..20 {
        assert_eq!(s.status(&poster(&format!("{i:064x}"), ID)).await, 401);
        assert_eq!(s.status(&format!("/c/{i:032x}/imdb/poster-default/{ID}.jpg")).await, 404);
    }
    assert_eq!(s.totals().await, json!({"requests": 40, "client_errors": 40}));
    assert_eq!(number(&s.state.db, "SELECT COUNT(*) FROM usage_api_keys").await, 0);
    assert!(number(&s.state.db, "SELECT COUNT(*) FROM usage_images").await <= 2);
}

#[tokio::test]
async fn a_redirect_and_the_request_it_leads_to_count_separately() {
    let s = server(true).await;
    let req = Request::builder().uri(poster(FREE, ID)).body(Body::empty()).unwrap();
    let res = s.app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::FOUND);
    let location = res.headers()["location"].to_str().unwrap().to_string();
    assert_eq!(s.totals().await, json!({"requests": 1, "redirects": 1}));
    assert_eq!(s.status(&location).await, 200);
    assert_eq!(s.status(&location).await, 200);
    assert_eq!(s.totals().await, json!({"requests": 3, "redirects": 1, "renders": 1, "hits": 1}));
    // `/c/` addresses have no key.
    assert_eq!(s.report().await["api_keys"][0]["requests"], 1);
}

#[tokio::test]
async fn a_stale_image_is_a_hit_and_a_background_render() {
    let s = server(false).await;
    s.status(&poster(FREE, ID)).await;
    let dir = std::path::Path::new(&s.state.config.cache_dir).join("posters/imdb");
    let file = std::fs::read_dir(dir).unwrap().next().unwrap().unwrap().path();
    let old = std::time::SystemTime::now() - Duration::from_secs(10 * DAY as u64);
    std::fs::File::options().write(true).open(&file).unwrap().set_modified(old).unwrap();
    s.state.image_mem_cache.invalidate_all();
    s.state.image_inflight.invalidate_all();

    assert_eq!(s.status(&poster(FREE, ID)).await, 200);
    s.background_work().await;
    assert_eq!(s.totals().await, json!({"requests": 2, "renders": 1, "hits": 1, "background_renders": 1}));

    // A refresh that fails made no image.
    std::fs::File::options().write(true).open(&file).unwrap().set_modified(old).unwrap();
    s.state.image_mem_cache.invalidate_all();
    s.state.image_inflight.invalidate_all();
    let base = cache::base_poster_path(&s.state.config.cache_dir, "/base.jpg", "w780").unwrap();
    std::fs::write(base, b"broken").unwrap();
    assert_eq!(s.status(&poster(FREE, ID)).await, 200);
    s.background_work().await;
    assert_eq!(s.totals().await, json!({"requests": 3, "renders": 1, "hits": 2, "background_renders": 1}));
}

/// These take a path of their own.
#[tokio::test]
async fn posters_that_prefer_fanart() {
    use openposterdb_api::services::fanart::FanartImages;
    let s = server_with(common::TestAppOptions::default()).await;
    let no_art = FanartImages { posters: vec![], logos: vec![], backdrops: vec![] };
    s.state.fanart_cache.insert("movie:777777".into(), Arc::new(no_art)).await;
    let uri = format!("{}&image_source=f", poster(FREE, ID));
    assert_eq!(s.status(&uri).await, 200);
    assert_eq!(s.totals().await, json!({"requests": 1, "renders": 1}));
    assert_eq!(s.status(&uri).await, 200);
    s.background_work().await;
    assert_eq!(s.totals().await, json!({"requests": 2, "renders": 1, "hits": 1}));
    // When it's no longer known that fanart has nothing, it is asked again in the background.
    s.state.fanart_negative.invalidate_all();
    assert_eq!(s.status(&uri).await, 200);
    s.background_work().await;
    assert_eq!(s.totals().await, json!({"requests": 3, "renders": 1, "hits": 2, "background_renders": 1}));
}

#[tokio::test]
async fn what_admins_do_is_not_counted() {
    let s = server(false).await;
    let token = common::setup_admin(&s.app).await;
    db::set_global_setting(&s.state.db, "ratings_limit", "0").await.unwrap();
    let req = Request::post(format!("/api/admin/posters/imdb/{ID}/fetch"))
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    assert_eq!(s.app.clone().oneshot(req).await.unwrap().status(), 200);
    assert_eq!(get(&s.app, "/api/admin/preview/poster?ratings_limit=0", Some(&token)).await.0, 200);
    assert_eq!(s.status(&format!("/{FREE}/isValid")).await, 200);
    assert_eq!(s.totals().await, json!({}));
}

#[tokio::test]
async fn keys_are_counted_until_deleted() {
    let s = server(false).await;
    let token = common::setup_admin(&s.app).await;
    let (a, key_a) = s.create_key(&token, "Jellyfin").await;
    let (b, key_b) = s.create_key(&token, "Plex").await;
    s.status(&poster(&key_a, ID)).await;
    s.status(&poster(&key_b, ID)).await;
    // Errors count for a valid key too.
    s.status(&poster(&key_b, "tt404")).await;
    let expected = json!([{"id": b, "name": "Plex", "requests": 2}, {"id": a, "name": "Jellyfin", "requests": 1}]);
    assert_eq!(s.report().await["api_keys"], expected);

    // Requests not saved yet when the key goes don't get in the way of the others.
    s.status(&poster(&key_b, ID)).await;
    s.status(&poster(&key_a, ID)).await;
    db::delete_api_key(&s.state.db, b).await.unwrap();
    let report = s.report().await;
    assert_eq!(report["api_keys"], json!([{"id": a, "name": "Jellyfin", "requests": 2}]));
    assert_eq!(report["keyed_requests"], 5, "a deleted key's requests still had a key");
    assert_eq!(report["totals"]["requests"], 5);
}

#[tokio::test]
async fn clearing_the_cache_keeps_the_history() {
    use axum::extract::{Query, State};
    use openposterdb_api::handlers::admin;
    let s = server(false).await;
    s.status(&poster(FREE, ID)).await;
    let before = s.report().await;
    let _ = admin::purge_all(State(s.state.clone()), Query(admin::PurgeAllQuery { ratings_index: true })).await.unwrap();
    let _ = admin::clear_posters(State(s.state.clone())).await.unwrap();
    assert_eq!(number(&s.state.db, "SELECT COUNT(*) FROM image_meta").await, 0);
    assert_eq!(s.report().await["totals"], before["totals"]);
}

// --- Upstream calls ---

/// Answers with these statuses in turn, then always 200 with an image.
async fn mock_upstream(statuses: &[u16]) -> String {
    let statuses = Arc::new(Mutex::new(VecDeque::from(statuses.to_vec())));
    let app = axum::Router::new().fallback(move || {
        let status = statuses.lock().unwrap().pop_front().unwrap_or(200);
        async move { (StatusCode::from_u16(status).unwrap(), jpeg()) }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(axum::serve(listener, app).into_future());
    base
}

fn tmdb(state: &AppState, base: &str) -> TmdbClient {
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    TmdbClient::new("test".into(), CountedClient { http, usage: state.usage.clone() })
        .with_api_base(base)
        .with_image_base(base)
}

#[tokio::test]
async fn every_attempt_counts_as_an_upstream_call() {
    let s = server(false).await;
    // API: a retried 503, a retried 429, then a 404, which is an answer.
    let client = tmdb(&s.state, &mock_upstream(&[503, 429, 404]).await);
    assert!(client.get::<Value>("/x", &[]).await.is_err());
    assert_eq!(s.report().await["upstream"], json!([{"service": "tmdb", "calls": 3, "errors": 2}]));

    // Image downloads: a retried 500, then the image; a 404.
    let client = tmdb(&s.state, &mock_upstream(&[500, 200, 404]).await);
    client.fetch_poster_bytes("/a.jpg", "w780").await.unwrap();
    client.fetch_poster_bytes("/a.jpg", "w780").await.unwrap_err();
    assert_eq!(s.report().await["upstream"], json!([{"service": "tmdb", "calls": 6, "errors": 3}]));

    // Nobody answers: three attempts.
    let client = tmdb(&s.state, "http://127.0.0.1:1");
    assert!(client.get::<Value>("/x", &[]).await.is_err());
    assert_eq!(s.report().await["upstream"], json!([{"service": "tmdb", "calls": 9, "errors": 6}]));
}

/// Trakt says how long to stay away. Lookups until then send nothing, whichever
/// clone of the client they use, and so count as nothing.
#[tokio::test]
async fn a_lookup_skipped_while_trakt_is_paused_does_not_count() {
    let s = server(false).await;
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = hits.clone();
    let app = axum::Router::new().fallback(move || async move {
        match counter.fetch_add(1, Ordering::SeqCst) {
            0 => StatusCode::NOT_FOUND.into_response(),
            _ => (StatusCode::TOO_MANY_REQUESTS, [("retry-after", "300")]).into_response(),
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(axum::serve(listener, app).into_future());

    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let client = TraktClient::new("test".into(), CountedClient { http, usage: s.state.usage.clone() })
        .with_api_base(&base);
    assert!(client.get_movie_rating("tt1").await.unwrap().is_none(), "a 404 is no failure");
    assert_eq!(s.report().await["upstream"], json!([{"service": "trakt", "calls": 1, "errors": 0}]));

    let clone = client.clone();
    assert!(matches!(client.get_movie_rating("tt2").await, Err(AppError::RateLimited("trakt"))));
    assert!(matches!(clone.get_show_rating("tt3").await, Err(AppError::RateLimited("trakt"))));
    assert!(matches!(clone.get_episode_rating("tt3", 1, 1).await, Err(AppError::RateLimited("trakt"))));
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    assert_eq!(s.report().await["upstream"], json!([{"service": "trakt", "calls": 2, "errors": 1}]));
}

#[tokio::test]
async fn an_api_that_refuses_the_key_is_an_error() {
    let s = server(false).await;
    // Neither is retried.
    let client = tmdb(&s.state, &mock_upstream(&[401, 403]).await);
    for calls in 1..=2 {
        assert!(client.get::<Value>("/x", &[]).await.is_err());
        assert_eq!(s.report().await["upstream"], json!([{"service": "tmdb", "calls": calls, "errors": calls}]));
    }
    // The image CDN may say so of an image it doesn't have.
    let client = tmdb(&s.state, &mock_upstream(&[403]).await);
    client.fetch_poster_bytes("/a.jpg", "w780").await.unwrap_err();
    assert_eq!(s.report().await["upstream"], json!([{"service": "tmdb", "calls": 3, "errors": 2}]));
}

#[tokio::test]
async fn an_api_answer_that_is_cut_off_is_one_error() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let s = server(false).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    // The first answer ends early, the second is complete.
    tokio::spawn(async move {
        for length in [100, 2] {
            let (mut stream, _) = listener.accept().await.unwrap();
            let _ = stream.read(&mut [0; 4096]).await.unwrap();
            let head = format!("HTTP/1.1 200 OK\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n{{}}");
            stream.write_all(head.as_bytes()).await.unwrap();
        }
    });
    let client = tmdb(&s.state, &base);
    let error = client.get::<Value>("/x", &[]).await.unwrap_err().to_string();
    assert!(!error.contains("api_key=test"), "{error}");
    assert_eq!(s.report().await["upstream"], json!([{"service": "tmdb", "calls": 1, "errors": 1}]));
    assert_eq!(client.get::<Value>("/x", &[]).await.unwrap(), json!({}));
    assert_eq!(s.report().await["upstream"], json!([{"service": "tmdb", "calls": 2, "errors": 1}]));
}

#[tokio::test]
async fn a_download_cut_off_by_its_time_budget_is_one_error() {
    let s = server(false).await;
    // Accepts connections but never answers.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let limits = ImageDownloadLimits::new(Duration::from_millis(200), Duration::from_secs(5), 1);
    let client = tmdb(&s.state, &base).with_image_limits(limits);
    client.fetch_poster_bytes("/a.jpg", "w780").await.unwrap_err();
    assert_eq!(s.report().await["upstream"], json!([{"service": "tmdb", "calls": 1, "errors": 1}]));
}

/// TMDB can't be asked about the title, but the image made before is served.
#[tokio::test]
async fn a_cached_image_served_despite_an_error_is_a_hit() {
    let s = server(false).await;
    let mut state = (*s.state).clone();
    state.tmdb = tmdb(&state, &mock_upstream(&[500; 9]).await);
    let state = Arc::new(state);
    let app = build_app(state.clone());
    let uri = format!("/{FREE}/imdb/poster-default/{ID}.jpg");
    assert_eq!(get(&app, &uri, None).await.0, 200);
    // Its rating sources are too old to trust, so it is looked up again in the background.
    let sql = "UPDATE available_ratings SET updated_at = 0, release_date = NULL";
    assert_eq!(state.db.execute_unprepared(sql).await.unwrap().rows_affected(), 1);
    state.available_ratings_cache.invalidate_all();
    state.id_cache.invalidate_all();
    assert_eq!(get(&app, &uri, None).await.0, 200);
    while state.refresh_locks.iter().next().is_some() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    // If the sources aren't known at all, the request itself looks the title up.
    let unknown = AvailableRatingsEntry { sources: None, is_expired: false, persisted: None };
    state.available_ratings_cache.insert(format!("imdb/{ID}"), unknown).await;
    assert_eq!(get(&app, &uri, None).await.0, 200);
    let report = s.report().await;
    assert_eq!((&report["totals"]["renders"], &report["totals"]["hits"]), (&json!(1), &json!(2)));
    assert_eq!(report["totals"]["server_errors"], 0);
}

// --- Shutdown ---

#[tokio::test]
async fn shutdown_saves_counts_at_the_signal_and_after_the_last_request() {
    let s = server(false).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let serving = tokio::spawn(openposterdb_api::serve(listener, s.state.clone(), async {
        stopped.await.unwrap();
    }));
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    assert_eq!(client.get(format!("{base}{}", poster(FREE, "tt404"))).send().await.unwrap().status(), 404);

    // Keep a request busy while the server is told to stop.
    let held = s.state.render_semaphore.clone().acquire_many_owned(4).await.unwrap();
    let request = tokio::spawn(client.get(format!("{base}{}", poster(FREE, ID))).send());
    tokio::time::sleep(Duration::from_millis(300)).await;
    stop.send(()).unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let saved = "SELECT SUM(client_errors) + 10 * SUM(renders) FROM usage_images";
    assert_eq!(number(&s.state.db, saved).await, 1, "saved at the signal");
    assert!(!serving.is_finished());

    drop(held);
    assert_eq!(request.await.unwrap().unwrap().status(), 200);
    serving.await.unwrap().unwrap();
    assert_eq!(number(&s.state.db, saved).await, 11, "saved when the last request was done");
}

// --- The endpoint ---

#[tokio::test]
async fn endpoint_needs_an_admin_and_a_known_range() {
    let (app, _state) = common::setup_test_app().await;
    let key_token = common::setup_api_key_session(&app).await;
    for uri in ["/api/admin/stats/usage", "/api/admin/stats/settings", "/api/admin/stats/cache"] {
        assert_eq!(get(&app, uri, None).await.0, StatusCode::UNAUTHORIZED);
        assert_eq!(get(&app, uri, Some(&key_token)).await.0, StatusCode::UNAUTHORIZED);
    }
    let (app, _state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;
    for range in ["", "1h", "7D", "365d"] {
        let (status, body) = get(&app, &format!("/api/admin/stats/usage?range={range}"), Some(&token)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{range}");
        assert!(body["error"].is_string());
    }
    let (status, body) = get(&app, "/api/admin/stats/usage", Some(&token)).await;
    assert_eq!((status, &body["range"]), (StatusCode::OK, &json!("7d")));
}

#[tokio::test]
async fn both_endpoints_say_whether_images_are_only_in_memory() {
    for external_cache_only in [false, true] {
        let options = common::TestAppOptions { external_cache_only, ..Default::default() };
        let (app, _state) = common::setup_test_app_with_options(options).await;
        let token = common::setup_admin(&app).await;
        for (uri, field) in [("/api/admin/stats/usage", "totals"), ("/api/admin/stats/cache", "by_kind")] {
            // The second answer of the cache figures is the one kept in memory.
            for _ in 0..2 {
                let (status, body) = get(&app, uri, Some(&token)).await;
                assert_eq!(status, StatusCode::OK);
                assert_eq!(body["external_cache_only"], external_cache_only, "{uri}");
                assert!(body[field].is_object(), "the figures are beside it, not nested");
            }
        }
    }
}

#[tokio::test]
async fn an_empty_history_is_all_zeros() {
    let (app, _state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;
    let zeros = json!({"requests": 0, "hits": 0, "renders": 0, "redirects": 0, "client_errors": 0, "server_errors": 0, "background_renders": 0});
    for (range, bucket_secs, count) in [("24h", HOUR, 24), ("7d", DAY, 7), ("30d", DAY, 30), ("90d", DAY, 90)] {
        let (_, mut body) = get(&app, &format!("/api/admin/stats/usage?range={range}"), Some(&token)).await;
        let buckets = body.as_object_mut().unwrap().remove("buckets").unwrap();
        let buckets = buckets.as_array().unwrap();
        assert_eq!(buckets.len(), count, "{range}");
        for pair in buckets.windows(2) {
            assert_eq!(pair[1]["start"].as_i64().unwrap() - pair[0]["start"].as_i64().unwrap(), bucket_secs);
        }
        let last = buckets.last().unwrap()["start"].as_i64().unwrap();
        assert_eq!(last % bucket_secs, 0);
        assert!((0..bucket_secs + 60).contains(&(chrono::Utc::now().timestamp() - last)), "ends with the current bucket");
        assert_eq!(
            body,
            json!({
                "external_cache_only": false, "range": range, "bucket_secs": bucket_secs, "tracking_since": null, "totals": zeros,
                "by_kind": {"poster": zeros, "logo": zeros, "backdrop": zeros, "episode": zeros},
                "upstream": [], "keyed_requests": 0, "api_keys": [], "settings_since": null, "settings": {}
            })
        );
    }
}

#[tokio::test]
async fn a_report_covers_its_range_only() {
    let (_app, state) = common::setup_test_app().await;
    let (hour, today) = (NOW - NOW % HOUR, NOW - NOW % DAY);
    let record = |time, kind, outcome| state.usage.record_at(time, kind, outcome, None);
    record(NOW, ImageType::Poster, Outcome::Hit);
    record(NOW, ImageType::Poster, Outcome::BackgroundRender);
    record(hour - 23 * HOUR, ImageType::Logo, Outcome::Redirect);
    record(hour - 23 * HOUR - 1, ImageType::Logo, Outcome::ServerError);
    state.usage.record_at(today - 6 * DAY, ImageType::Episode, Outcome::Render, Some(1));
    record(today - 6 * DAY - 1, ImageType::Episode, Outcome::ClientError);
    for id in 1..=25 {
        state.usage.record_at(hour, ImageType::Poster, Outcome::Hit, Some(id));
    }
    state.usage.flush(&state.db).await.unwrap();
    state.db.execute_unprepared("INSERT INTO admin_users (id, username, password_hash) VALUES (1, 'a', 'b')").await.unwrap();
    for id in 1..=25 {
        let sql = format!("INSERT INTO api_keys (id, name, key_hash, key_prefix, created_by) VALUES ({id}, 'k{id}', '{id}', '', 1)");
        state.db.execute_unprepared(&sql).await.unwrap();
    }

    let day = usage::report(&state.db, UsageRange::Day, NOW).await.unwrap();
    assert_eq!((day.totals.requests, day.totals.background_renders), (27, 1));
    assert_eq!((day.buckets[0].start, day.buckets[0].counts.redirects), (hour - 23 * HOUR, 1));
    assert_eq!((day.buckets[23].start, day.buckets[23].counts.hits), (hour, 26));
    assert_eq!(day.tracking_since, Some(today - 6 * DAY - HOUR));
    assert_eq!((day.api_keys.len(), day.keyed_requests), (20, 25));

    let week = usage::report(&state.db, UsageRange::Week, NOW).await.unwrap();
    assert_eq!((week.totals.requests, week.totals.server_errors, week.totals.client_errors), (29, 1, 0));
    assert_eq!((week.buckets[0].start, week.buckets[0].counts.renders), (today - 6 * DAY, 1));
    assert_eq!(week.by_kind["episode"].requests, 1);
    assert_eq!(week.keyed_requests, 26);
    let sum: i64 = week.buckets.iter().map(|b| b.counts.requests).sum();
    assert_eq!(sum, week.totals.requests);

    let month = usage::report(&state.db, UsageRange::Month, NOW).await.unwrap();
    assert_eq!((month.totals.requests, month.totals.client_errors), (30, 1));
}

// --- Settings ---

/// The counts of a setting as `[from_url, from_api_key, from_defaults]`, and its values.
fn setting(report: &Value, name: &str) -> (Value, Value) {
    let usage = &report["settings"][name];
    let origins = [&usage["from_url"], &usage["from_api_key"], &usage["from_defaults"]];
    assert_eq!(usage["requests"].as_i64(), origins.iter().map(|n| n.as_i64()).sum(), "{name}");
    let values = usage["values"].as_array().unwrap().iter().map(|v| json!([v["value"], v["requests"]])).collect();
    (json!(origins), values)
}

#[tokio::test]
async fn settings_are_counted_by_value_and_origin() {
    let s = server(true).await;
    let token = common::setup_admin(&s.app).await;
    let (id, key) = s.create_key(&token, "Own settings").await;
    let mut own = db::RenderSettings { is_default: false, ratings_limit: 0, ..Default::default() };
    own.poster_badge_shape = db::BadgeShape::Pill;
    s.state.settings_cache.insert(id, Arc::new(own)).await;

    // Redirects, so that nothing is asked for artwork in these languages and sizes.
    assert_eq!(s.status(&poster(FREE, ID)).await, 302);
    assert_eq!(s.status(&format!("{}&badge_shape=p&imageSize=large&lang=zz", poster(FREE, ID))).await, 302);
    assert_eq!(s.status(&format!("/{key}/imdb/poster-default/{ID}.jpg?badge_size=xl")).await, 302);

    let report = s.report().await;
    assert_eq!(setting(&report, "badge_shape"), (json!([1, 1, 1]), json!([["p", 2], ["r", 1]])));
    assert_eq!(setting(&report, "ratings_limit"), (json!([2, 1, 0]), json!([["0", 3]])));
    assert_eq!(setting(&report, "badge_size"), (json!([1, 0, 2]), json!([["m", 2], ["xl", 1]])));
    // Has no setting of its own, so the key's settings can't be where it came from.
    assert_eq!(setting(&report, "imageSize"), (json!([1, 0, 2]), json!([["medium", 2], ["large", 1]])));
    // Made up languages share one row. The key saved the default, which is no choice.
    assert_eq!(setting(&report, "lang"), (json!([1, 0, 2]), json!([["en", 2], ["other", 1]])));
    assert!(report["settings_since"].is_i64());
}

#[tokio::test]
async fn excluded_sources_count_each_but_their_request_once() {
    let s = server(false).await;
    for query in ["", "&ratings_exclude=rt,imdb", "&ratings_exclude=rt"] {
        assert_eq!(s.status(&format!("{}{query}", poster(FREE, ID))).await, 200);
    }
    let report = s.report().await;
    assert_eq!(setting(&report, "ratings_exclude"), (json!([2, 0, 1]), json!([["rt", 2], ["", 1], ["imdb", 1]])));
}

#[tokio::test]
async fn only_settings_with_an_effect_on_the_image_are_counted() {
    let s = server(true).await;
    let names = |report: &Value| report["settings"].as_object().unwrap().keys().cloned().collect::<Vec<_>>();
    // Parameters that don't apply are ignored here like they are when rendering.
    let uri = format!("/{FREE}/imdb/logo-default/{ID}.png?position=tl&blur=true&split=true&textless=true");
    assert_eq!(s.status(&uri).await, 302);
    let logo = names(&s.report().await);
    for name in ["position", "badge_direction", "blur", "split", "textless", "fit", "edge_inset_x"] {
        assert!(!logo.contains(&name.to_string()), "{name}");
    }
    assert!(logo.contains(&"lang".to_string()));

    assert_eq!(s.status(&format!("/{FREE}/imdb/episode-default/{ID}.jpg?blur=true")).await, 302);
    let report = s.report().await;
    assert_eq!(setting(&report, "blur"), (json!([1, 0, 0]), json!([["true", 1]])));
    assert_eq!(report["settings"]["lang"]["requests"], 1);
    assert_eq!(report["settings"]["image_source"]["requests"], 1);

    assert_eq!(s.status(&format!("/{FREE}/imdb/backdrop-default/{ID}.jpg?edge_inset_x=999")).await, 302);
    assert_eq!(setting(&s.report().await, "edge_inset_x"), (json!([1, 0, 0]), json!([["50", 1]])));
}

#[tokio::test]
async fn refused_and_content_addressed_requests_count_no_settings() {
    let s = server(true).await;
    assert_eq!(s.status(&format!("/{FREE}/imdb/poster-default/{ID}.jpg?lang=!")).await, 400);
    assert_eq!(s.status(&format!("/{FREE}/imdb/poster-default/{ID}.jpg?ratings_limit=99")).await, 400);
    assert_eq!(s.status(&poster(&"0".repeat(64), ID)).await, 401);
    let report = s.report().await;
    assert_eq!((&report["settings"], &report["settings_since"]), (&json!({}), &Value::Null));

    let req = Request::builder().uri(poster(FREE, ID)).body(Body::empty()).unwrap();
    let res = s.app.clone().oneshot(req).await.unwrap();
    let address = res.headers()["location"].to_str().unwrap().to_string();
    assert_eq!(s.status(&address).await, 200);
    assert_eq!(s.report().await["settings"]["ratings_limit"]["requests"], 1);
}

// --- Settings chosen together ---

async fn pairs(s: &Server, range: UsageRange) -> Value {
    s.state.usage.flush(&s.state.db).await.unwrap();
    let now = chrono::Utc::now().timestamp();
    serde_json::to_value(setting_pairs::report(&s.state.db, range, now).await.unwrap()).unwrap()
}

fn no_query() -> ImageQuery {
    serde_json::from_value(json!({})).unwrap()
}

/// The choices of a list with their requests, as "setting=value" or "a + b".
fn chosen(list: &Value) -> Vec<(String, i64)> {
    let name = |c: &Value| match c["value"].as_str() {
        Some(value) => format!("{}={value}", c["setting"].as_str().unwrap()),
        None => c["setting"].as_str().unwrap().to_string(),
    };
    let entry = |c: &Value| if c["a"].is_object() { format!("{} + {}", name(&c["a"]), name(&c["b"])) } else { name(c) };
    list.as_array().unwrap().iter().map(|c| (entry(c), c["requests"].as_i64().unwrap())).collect()
}

fn owned(list: &[(&str, i64)]) -> Vec<(String, i64)> {
    list.iter().map(|&(name, n)| (name.to_string(), n)).collect()
}

#[tokio::test]
async fn settings_in_one_url_are_counted_together() {
    let s = server(true).await;
    let url = |kind: &str, query: &str| format!("/{FREE}/imdb/{kind}-default/{ID}.jpg?{query}");
    for query in ["", "badge_shape=p", "badge_shape=p&lang=de", "lang=de&badge_shape=p"] {
        assert_eq!(s.status(&url("poster", query)).await, 302);
    }
    // Has no effect on logos, so it isn't chosen.
    assert_eq!(s.status(&url("logo", "blur=true&lang=de")).await, 302);

    let report = pairs(&s, UsageRange::Week).await;
    assert_eq!((&report["requests"], &report["requests_with_choice"]), (&json!(5), &json!(4)));
    assert_eq!(chosen(&report["settings"]), owned(&[("badge_shape", 3), ("lang", 3)]));
    assert_eq!(chosen(&report["values"]), owned(&[("badge_shape=p", 3), ("lang=de", 3)]));
    assert_eq!(chosen(&report["setting_pairs"]), owned(&[("badge_shape + lang", 2)]));
    let pair = &report["setting_pairs"][0];
    assert_eq!((&pair["a_requests"], &pair["b_requests"]), (&json!(3), &json!(3)));
    assert_eq!(chosen(&report["value_pairs"]), owned(&[("badge_shape=p + lang=de", 2)]));
    // Of 4 posters, 3 have the shape and 2 the language. The logo adds nothing.
    assert_eq!(report["value_pairs"][0]["expected"], 1.5);
}

#[tokio::test]
async fn only_what_a_key_changes_is_chosen() {
    let s = server(true).await;
    let token = common::setup_admin(&s.app).await;
    let (id, key) = s.create_key(&token, "Own settings").await;
    let own = db::RenderSettings {
        is_default: false,
        poster_badge_shape: db::BadgeShape::Pill,
        ratings_exclude: "rt,rta".into(),
        backdrop_edge_inset_x: 7,
        ..Default::default()
    };
    s.state.settings_cache.insert(id, Arc::new(own)).await;
    assert_eq!(s.status(&format!("/{key}/imdb/poster-default/{ID}.jpg")).await, 302);
    let report = pairs(&s, UsageRange::Month).await;
    assert_eq!(chosen(&report["settings"]), owned(&[("badge_shape", 1), ("ratings_exclude", 1)]));
    let expected = [
        ("badge_shape=p + ratings_exclude=rt", 1),
        ("badge_shape=p + ratings_exclude=rta", 1),
        ("ratings_exclude=rt + ratings_exclude=rta", 1),
    ];
    assert_eq!(chosen(&report["value_pairs"]), owned(&expected));

    assert_eq!(s.status(&format!("/{key}/imdb/backdrop-default/{ID}.jpg?badge_size=l")).await, 302);
    let report = pairs(&s, UsageRange::Month).await;
    assert!(chosen(&report["setting_pairs"]).contains(&("badge_size + edge_inset_x".into(), 1)));
    assert!(!report["values"].to_string().contains("edge_inset"), "their values are not recorded");
}

/// As the URL builder of the web interface does for five settings.
#[tokio::test]
async fn defaults_in_the_url_are_not_chosen() {
    let s = server(true).await;
    let url = format!("/{FREE}/imdb/poster-default/{ID}.jpg?position=bc&label_style=o&ratings_limit=3&imageSize=medium");
    assert_eq!(s.status(&url).await, 302);
    assert_eq!(s.status(&url.replace("=bc", "=tl")).await, 302);
    let report = pairs(&s, UsageRange::Week).await;
    assert_eq!((&report["requests"], &report["requests_with_choice"]), (&json!(2), &json!(1)));
    assert_eq!(chosen(&report["settings"]), owned(&[("position", 1)]));
    let usage = s.report().await;
    let in_url = |name: &str| [&usage["settings"][name]["from_url"], &usage["settings"][name]["url_changed"]].map(|n| n.as_i64());
    assert_eq!(in_url("position"), [Some(2), Some(1)]);
    assert_eq!(in_url("label_style"), [Some(2), Some(0)]);
    assert_eq!(in_url("imageSize"), [Some(2), Some(0)]);
}

#[test]
fn a_key_changes_a_setting_if_its_whole_value_differs() {
    let changed = |edit: fn(&mut db::RenderSettings)| {
        let global = db::RenderSettings { ratings_exclude: "rt,imdb".into(), lang: "xx".into(), ..Default::default() };
        let mut own = db::RenderSettings { is_default: false, ..global.clone() };
        edit(&mut own);
        let used = used_settings(&own, &global, &no_query(), ImageType::Poster, None);
        let mut names: Vec<_> = used.iter().filter(|u| u.origin == SettingOrigin::ApiKey).map(|u| u.setting).collect();
        names.dedup();
        names
    };
    assert!(changed(|_| {}).is_empty());
    // Still has the same source first.
    assert_eq!(changed(|s| s.ratings_order = "mal,trakt,imdb".into()), ["ratings_order"]);
    // Both are recorded as "other".
    assert_eq!(changed(|s| s.lang = "yy".into()), ["lang"]);
    assert!(changed(|s| s.ratings_exclude = "imdb,rt".into()).is_empty(), "the same sources");
    assert_eq!(changed(|s| s.ratings_exclude = "".into()), ["ratings_exclude"]);
}

#[test]
fn settings_apply_to_the_same_images_everywhere() {
    let settings = db::RenderSettings::default();
    let names = |kind| -> Vec<_> {
        used_settings(&settings, &settings, &no_query(), kind, None).iter().map(|u| u.setting).collect()
    };
    let all: Vec<_> = ImageType::ALL.into_iter().flat_map(names).collect();
    for kind in ImageType::ALL {
        for name in &all {
            assert_eq!(names(kind).contains(name), setting_pairs::applies_to(name, kind), "{name} {kind:?}");
        }
    }
}

#[tokio::test]
async fn pairs_only_compare_images_that_both_settings_apply_to() {
    let s = server(true).await;
    let url = |kind: &str, query: &str| format!("/{FREE}/imdb/{kind}-default/{ID}.jpg?{query}");
    for (kind, query) in [
        ("poster", "lang=de&position=tl"),
        ("poster", "lang=de"),
        ("logo", "lang=de"),
        ("backdrop", "position=tl"),
        ("episode", "blur=true"),
    ] {
        assert_eq!(s.status(&url(kind, query)).await, 302);
    }
    let report = pairs(&s, UsageRange::Week).await;
    // Episodes have no language, so those two can't meet. Position and blur could.
    assert_eq!(chosen(&report["setting_pairs"]), owned(&[("lang + position", 1), ("blur + position", 0)]));
    let pair = &report["setting_pairs"][0];
    assert_eq!((&pair["a_requests"], &pair["b_requests"]), (&json!(2), &json!(1)));
    assert_eq!(pair["expected"], 1.0);
}

#[tokio::test]
async fn the_report_has_the_current_defaults() {
    let s = server(false).await;
    let token = common::setup_admin(&s.app).await;
    let global = db::RenderSettings {
        ratings_limit: 4,
        logo_ratings_limit: 4,
        backdrop_ratings_limit: 6,
        episode_ratings_limit: 1,
        ratings_exclude: "rt,imdb".into(),
        ..Default::default()
    };
    s.state.global_settings_cache.insert((), Arc::new(global)).await;
    let (status, body) = get(&s.app, "/api/admin/stats/settings", Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
    let defaults = &body["defaults"];
    let all = json!(["poster", "logo", "backdrop", "episode"]);
    assert_eq!(
        defaults["ratings_limit"],
        json!([
            {"value": "4", "images": ["poster", "logo"]},
            {"value": "6", "images": ["backdrop"]},
            {"value": "1", "images": ["episode"]}
        ])
    );
    assert_eq!(defaults["lang"], json!([{"value": "en", "images": ["poster", "logo"]}]));
    assert_eq!(defaults["ratings_exclude"], json!([{"value": "imdb", "images": all}, {"value": "rt", "images": all}]));
    assert_eq!(defaults["imageSize"], json!([{"value": "medium", "images": all}]));
}

#[tokio::test]
async fn setting_pairs_cover_whole_days_and_expire() {
    let (_app, state) = common::setup_test_app().await;
    let token = common::setup_admin(&_app).await;
    let (status, _) = get(&_app, "/api/admin/stats/settings?range=24h", Some(&token)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let all = setting_pairs::pairs(&[]);
    for days in [0, 6, 7, 89, 91] {
        state.usage.record_settings_at(NOW - days * DAY, ImageType::Poster, &[], &all);
    }
    state.usage.flush(&state.db).await.unwrap();
    for (range, requests) in [(UsageRange::Week, 2), (UsageRange::Month, 3), (UsageRange::Quarter, 4)] {
        assert_eq!(setting_pairs::report(&state.db, range, NOW).await.unwrap().requests, requests);
    }
    assert_eq!(usage::delete_expired(&state.db, NOW).await.unwrap(), 1);
    assert_eq!(setting_pairs::report(&state.db, UsageRange::Quarter, NOW).await.unwrap().requests, 4);
}
