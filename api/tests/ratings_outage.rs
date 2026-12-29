//! When a ratings provider fails, a title's ratings come back without the badges
//! it supplies. An image that already shows them must not be replaced by, or
//! passed over for, one that doesn't. Nor must it give way to an error when TMDB
//! can't be asked about the title.
//!
//! The second half is about stored ratings that have expired: a request whose image
//! is cached doesn't wait for the title to be looked up again.
//!
//! Requests go through the app router. TMDB (API and image CDN) and MDBList are a
//! local mock; any other request is refused. Failed MDBList calls are retried
//! after two seconds, so most tests put the result of a failure straight into
//! the ratings cache.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU16, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use axum::body::Body;
use axum::extract::{Path as UrlPath, State};
use axum::http::{Request, StatusCode};
use axum::middleware::{from_fn_with_state, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Json;
use openposterdb_api::cache::AvailableRatingsEntry;
use openposterdb_api::id::{MediaType, ResolvedId};
use openposterdb_api::services::mdblist::MdblistClient;
use openposterdb_api::services::ratings::{RatingBadge, RatingSource, RatingsResult};
use openposterdb_api::services::tmdb::TmdbClient;
use openposterdb_api::AppState;
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use serde_json::json;
use tower::ServiceExt;

const SERIES: &str = "tmdb/series-1396";
const EPISODE: &str = "tmdb/episode-1396-S1E1";
const KINDS: [&str; 4] = ["poster", "logo", "backdrop", "episode"];

/// Never released, so images and stored ratings expire after a day.
const RELEASE_DATE: &str = "2099-01-01";

/// What cached files are replaced with, to recognise them later.
const OLD: &[u8] = b"the image from before";

fn id_of(kind: &str) -> &'static str {
    if kind == "episode" { EPISODE } else { SERIES }
}

/// The badges of an image for which both ratings were found. Episodes show one.
fn complete_badges(kind: &str) -> &'static str {
    if kind == "episode" { "i" } else { "it" }
}

/// Write a recognisable image from ten days ago.
fn write_stale(path: &Path) {
    std::fs::write(path, OLD).unwrap();
    let old = SystemTime::now() - Duration::from_secs(10 * 24 * 3600);
    std::fs::File::options().write(true).open(path).unwrap().set_modified(old).unwrap();
}

fn picture(file: &str) -> Vec<u8> {
    // The width of a rendered image: resizing is slow in debug builds.
    let (w, h, format) = match file {
        "logo.png" => (780, 200, image::ImageFormat::Png),
        "backdrop.jpg" => (1920, 1080, image::ImageFormat::Jpeg),
        "still.jpg" => (780, 439, image::ImageFormat::Jpeg),
        _ => (580, 870, image::ImageFormat::Jpeg),
    };
    let img = image::RgbImage::from_pixel(w, h, image::Rgb([128; 3]));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img).write_to(&mut out, format).unwrap();
    out.into_inner()
}

/// The status an API answers with, after how long, and how often it was asked.
#[derive(Clone)]
struct Api {
    status: Arc<AtomicU16>,
    delay_ms: Arc<AtomicU64>,
    calls: Arc<AtomicUsize>,
}

impl Api {
    fn working() -> Self {
        Self { status: Arc::new(AtomicU16::new(200)), delay_ms: Default::default(), calls: Default::default() }
    }
}

async fn answer(State(api): State<Api>, req: Request<Body>, next: Next) -> Response {
    api.calls.fetch_add(1, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(api.delay_ms.load(Ordering::SeqCst))).await;
    match api.status.load(Ordering::SeqCst) {
        200 => next.run(req).await,
        status => StatusCode::from_u16(status).unwrap().into_response(),
    }
}

async fn mock_upstream(tmdb: Api, mdblist: Api) -> String {
    let ratings = json!({"ratings": [{"source": "imdb", "value": 9.5, "score": 95.0, "votes": 10}], "ids": {}});
    let image = |path: &str| json!([{"file_path": path, "iso_639_1": "en", "vote_average": 5.0, "aspect_ratio": 1.0}]);
    let images = json!({
        "posters": image("/poster.jpg"), "logos": image("/logo.png"),
        "backdrops": [{"file_path": "/backdrop.jpg", "iso_639_1": null, "vote_average": 5.0, "aspect_ratio": 1.78}]
    });
    let series = json!({"poster_path": "/poster.jpg", "first_air_date": RELEASE_DATE, "vote_average": 8.4, "external_ids": {}});
    let episode = json!({"still_path": "/still.jpg", "air_date": RELEASE_DATE, "vote_average": 8.4, "external_ids": {}});
    let mdblist = axum::Router::new()
        .route("/mdblist/tmdb/show/1396", get(|| async { Json(ratings) }))
        .layer(from_fn_with_state(mdblist, answer));
    let app = axum::Router::new()
        .route("/tv/1396", get(|| async { Json(series) }))
        .route("/tv/1396/season/1/episode/1", get(|| async { Json(episode) }))
        .route("/tv/1396/images", get(|| async { Json(images) }))
        .layer(from_fn_with_state(tmdb, answer))
        .route("/t/p/{size}/{file}", get(|UrlPath((_, file)): UrlPath<(String, String)>| async move { picture(&file) }))
        .merge(mdblist);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(axum::serve(listener, app).into_future());
    base
}

struct Server {
    app: axum::Router,
    state: Arc<AppState>,
    tmdb: Api,
    mdblist: Api,
    dir: tempfile::TempDir,
}

impl Server {
    async fn start(external_cache_only: bool) -> Self {
        Self::start_with(common::TestAppOptions { external_cache_only, ..Default::default() }).await
    }

    async fn start_with(options: common::TestAppOptions) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (_app, state) = common::setup_test_app_with_options(common::TestAppOptions {
            cache_dir_override: Some(dir.path().to_string_lossy().into_owned()),
            free_key_enabled: Some(true),
            disable_fanart: true,
            ..options
        })
        .await;
        let (tmdb, mdblist) = (Api::working(), Api::working());
        let base = mock_upstream(tmdb.clone(), mdblist.clone()).await;
        let proxy = reqwest::Proxy::custom(|url| (url.host_str() != Some("127.0.0.1")).then_some("http://127.0.0.1:9"));
        let http = reqwest::Client::builder().proxy(proxy).build().unwrap();
        let mut st = (*state).clone();
        st.tmdb = TmdbClient::new("test".into(), http.clone())
            .with_api_base(&base)
            .with_image_base(&format!("{base}/t/p"));
        st.mdblist = Some(MdblistClient::new("test".into(), http).with_api_base(&format!("{base}/mdblist")));
        let state = Arc::new(st);
        Self { app: openposterdb_api::build_app(state.clone()), state, tmdb, mdblist, dir }
    }

    /// Request an image, then wait until everything it set off in the background
    /// is done.
    async fn request(&self, kind: &str, query: &str) -> (StatusCode, Vec<u8>) {
        let answer = self.answer(kind, query).await;
        self.background_work().await;
        answer
    }

    /// Request an image, without waiting for what it set off.
    async fn answer(&self, kind: &str, query: &str) -> (StatusCode, Vec<u8>) {
        let (id_type, value) = id_of(kind).split_once('/').unwrap();
        let ext = if kind == "logo" { "png" } else { "jpg" };
        let uri = format!("/t0-free-rpdb/{id_type}/{kind}-default/{value}.{ext}?{query}");
        let req = Request::builder().uri(&uri).body(Body::empty()).unwrap();
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (status, body.to_vec())
    }

    async fn background_work(&self) {
        let start = Instant::now();
        while self.state.refresh_locks.iter().next().is_some() || self.state.cross_id_semaphore.available_permits() < 8 {
            assert!(start.elapsed() < Duration::from_secs(30), "background work did not finish");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// Render an image, then make its stored ratings and, if `stale`, the image itself
    /// look old. Either way the file is recognisable, and nothing is left in memory.
    async fn with_expired_ratings(&self, kind: &str, stale: bool) {
        self.set_ratings(true, false).await;
        self.get(kind, "").await;
        self.make_stale(kind);
        if !stale {
            self.touch_file(kind);
        }
        self.expire_stored_ratings(kind).await;
        self.totals().await;
        self.exec("DELETE FROM usage_images").await;
    }

    /// Make the only file of a kind look new.
    fn touch_file(&self, kind: &str) {
        let path = self.path(kind, self.files(kind).keys().next().unwrap());
        std::fs::File::options().write(true).open(path).unwrap().set_modified(SystemTime::now()).unwrap();
    }

    /// Where the image with this cache key is cached.
    fn path(&self, kind: &str, key: &str) -> PathBuf {
        let ext = if kind == "logo" { "png" } else { "jpg" };
        self.dir.path().join(format!("{kind}s/{key}.{ext}"))
    }

    /// Have the next request look the title up itself although its sources are stored,
    /// as after a failed read of the database.
    async fn forget_sources(&self, kind: &str) {
        let entry = AvailableRatingsEntry { sources: None, is_expired: false, persisted: None };
        self.state.available_ratings_cache.insert(id_of(kind).into(), entry).await;
    }

    /// Have the episode's ID stand for the series, as if TMDB had dropped the episode.
    async fn drop_episode(&self) {
        let resolved = ResolvedId {
            imdb_id: None,
            tmdb_id: 1396,
            tvdb_id: None,
            media_type: MediaType::Tv,
            poster_path: Some("/poster.jpg".into()),
            release_date: Some(RELEASE_DATE.into()),
            episode: None,
        };
        self.state.id_cache.insert(EPISODE.into(), resolved).await;
    }

    /// Have the next lookup of the title take a while.
    fn slow_down_tmdb(&self) {
        self.tmdb.delay_ms.store(500, Ordering::SeqCst);
        self.tmdb.calls.store(0, Ordering::SeqCst);
        self.state.id_cache.invalidate_all();
    }

    /// Whether the next request would find the title's sources expired.
    async fn is_marked_expired(&self, kind: &str) -> Option<bool> {
        self.state.available_ratings_cache.get(id_of(kind)).await.map(|e| e.is_expired)
    }

    /// `(hits, renders, background_renders)` counted so far.
    async fn totals(&self) -> (i64, i64, i64) {
        self.state.usage.flush(&self.state.db).await.unwrap();
        let sql = "SELECT COALESCE(SUM(hits), 0), COALESCE(SUM(renders), 0), COALESCE(SUM(background_renders), 0) FROM usage_images";
        let row = self.state.db.query_one(Statement::from_string(DbBackend::Sqlite, sql)).await.unwrap().unwrap();
        let n = |i| row.try_get_by_index(i).unwrap();
        (n(0), n(1), n(2))
    }

    async fn get(&self, kind: &str, query: &str) -> Vec<u8> {
        let (status, body) = self.request(kind, query).await;
        assert_eq!(status, StatusCode::OK, "{kind}: {}", String::from_utf8_lossy(&body));
        body
    }

    /// Have the title looked up again, with TMDB answering `status`.
    fn break_tmdb(&self, status: u16) {
        self.tmdb.status.store(status, Ordering::SeqCst);
        self.state.id_cache.invalidate_all();
    }

    /// Set the ratings that a lookup gives, as if just fetched: always TMDB's, and
    /// IMDb's if `imdb`.
    async fn set_ratings(&self, imdb: bool, incomplete: bool) {
        let sources: &[_] = if imdb { &[RatingSource::Imdb, RatingSource::Tmdb] } else { &[RatingSource::Tmdb] };
        self.set_sources(sources, incomplete).await;
    }

    /// Like [`set_ratings`](Self::set_ratings), for any sources in the order in which
    /// a lookup gives them.
    async fn set_sources(&self, sources: &[RatingSource], incomplete: bool) {
        let badge = |source: &RatingSource| {
            let value = match source {
                RatingSource::Tmdb => "84%",
                RatingSource::Letterboxd => "4.2",
                _ => "9.5",
            };
            RatingBadge { source: *source, value: value.into() }
        };
        let badges = sources.iter().map(badge).collect();
        let result = RatingsResult { badges, incomplete, ..Default::default() };
        for key in ["1396/tv", "1396/episode/S1E1"] {
            self.state.ratings_cache.insert(key.into(), result.clone()).await;
        }
    }

    /// All rendered files of a kind, by cache key.
    fn files(&self, kind: &str) -> BTreeMap<String, Vec<u8>> {
        let list = |dir: &Path| -> Vec<PathBuf> {
            std::fs::read_dir(dir).map_or(vec![], |d| d.map(|e| e.unwrap().path()).collect())
        };
        let root = self.dir.path().join(format!("{kind}s"));
        list(&root)
            .iter()
            .flat_map(|d| list(d))
            .map(|f| {
                let key = f.strip_prefix(&root).unwrap().with_extension("").to_string_lossy().into_owned();
                (key, std::fs::read(&f).unwrap())
            })
            .collect()
    }

    /// The badges in the keys of the rendered files of a kind.
    fn badges_on_disk(&self, kind: &str) -> Vec<String> {
        let badges = |key: &String| key.split(['@', '.']).nth(1).unwrap().to_string();
        self.files(kind).keys().map(badges).collect()
    }

    /// Replace the only cached file of a kind with a recognisable one from ten
    /// days ago, and forget what is held in memory.
    fn make_stale(&self, kind: &str) {
        let files = self.files(kind);
        assert_eq!(files.len(), 1, "{:?}", files.keys());
        write_stale(&self.path(kind, files.keys().next().unwrap()));
        self.state.image_mem_cache.invalidate_all();
    }

    async fn exec(&self, sql: &str) {
        self.state.db.execute_unprepared(sql).await.unwrap();
    }

    /// Make the stored ratings look this old. Returns the resulting row.
    async fn age_stored_ratings(&self, kind: &str, secs: i64) -> Option<(String, i64)> {
        self.exec(&format!("UPDATE available_ratings SET updated_at = unixepoch() - {secs}")).await;
        self.state.available_ratings_cache.invalidate_all();
        self.stored_ratings(kind).await
    }

    async fn expire_stored_ratings(&self, kind: &str) -> Option<(String, i64)> {
        self.age_stored_ratings(kind, 10 * 24 * 3600).await
    }

    /// `(sources, updated_at)` of the title's row.
    async fn stored_ratings(&self, kind: &str) -> Option<(String, i64)> {
        let sql = "SELECT sources, updated_at FROM available_ratings WHERE id_key = ?";
        let query = Statement::from_sql_and_values(DbBackend::Sqlite, sql, [id_of(kind).into()]);
        let row = self.state.db.query_one(query).await.unwrap()?;
        Some((row.try_get("", "sources").unwrap(), row.try_get("", "updated_at").unwrap()))
    }

    /// `updated_at` of all `image_meta` rows, by cache key.
    async fn image_rows(&self) -> BTreeMap<String, i64> {
        let query = Statement::from_string(DbBackend::Sqlite, "SELECT cache_key, updated_at FROM image_meta");
        let rows = self.state.db.query_all(query).await.unwrap();
        rows.iter().map(|r| (r.try_get("", "cache_key").unwrap(), r.try_get("", "updated_at").unwrap())).collect()
    }
}

/// The real thing: MDBList's quota runs out, and is available again later.
#[tokio::test]
async fn background_refresh_waits_for_mdblist_to_recover() {
    let s = Server::start(false).await;
    s.get("poster", "").await;
    assert_eq!(s.badges_on_disk("poster"), ["it"]);

    s.make_stale("poster");
    s.exec("UPDATE image_meta SET updated_at = 1").await;
    let row = s.age_stored_ratings("poster", 100).await;
    let (files, image_rows) = (s.files("poster"), s.image_rows().await);
    s.state.ratings_cache.invalidate_all();
    s.mdblist.status.store(429, Ordering::SeqCst);
    s.mdblist.calls.store(0, Ordering::SeqCst);
    // The later requests also find the image due, but don't ask MDBList again.
    for _ in 0..3 {
        assert_eq!(s.get("poster", "").await, OLD);
        s.state.image_mem_cache.invalidate_all();
    }
    assert_eq!(s.mdblist.calls.load(Ordering::SeqCst), 2, "one attempt and its retry");
    assert_eq!(s.files("poster"), files);
    assert_eq!(s.image_rows().await, image_rows);
    assert_eq!(s.stored_ratings("poster").await, row);

    s.mdblist.status.store(200, Ordering::SeqCst);
    s.state.ratings_cache.invalidate_all();
    assert_eq!(s.get("poster", "").await, OLD);
    assert_eq!(s.badges_on_disk("poster"), ["it"]);
    assert_ne!(s.files("poster"), files, "refreshed");
    assert_ne!(s.image_rows().await, image_rows);
    let stored = s.stored_ratings("poster").await;
    assert_eq!(stored.as_ref().unwrap().0, "it");
    assert_ne!(stored, row);
}

#[tokio::test]
async fn background_refresh_keeps_every_kind_of_image() {
    for kind in KINDS {
        let s = Server::start(false).await;
        s.set_ratings(true, false).await;
        s.get(kind, "").await;
        s.make_stale(kind);
        let row = s.age_stored_ratings(kind, 100).await;
        let files = s.files(kind);
        s.set_ratings(false, true).await;
        assert_eq!(s.get(kind, "").await, OLD, "{kind}");
        assert_eq!(s.files(kind), files, "{kind}");
        assert_eq!(s.stored_ratings(kind).await, row, "{kind}");
    }
}

/// The stored ratings have expired too. They are looked up in the background, or by the
/// request itself if it doesn't know them.
#[tokio::test]
async fn request_with_expired_ratings_serves_the_existing_image() {
    for kind in KINDS {
        for is_known in [true, false] {
            let s = Server::start(false).await;
            s.set_ratings(true, false).await;
            s.get(kind, "").await;
            s.make_stale(kind);
            let row = s.expire_stored_ratings(kind).await;
            let files = s.files(kind);
            s.set_ratings(false, true).await;
            if !is_known {
                s.forget_sources(kind).await;
            }
            // The second request finds the sources in memory.
            for _ in 0..2 {
                assert_eq!(s.get(kind, "").await, OLD, "{kind}");
                let in_memory = s.state.available_ratings_cache.get(id_of(kind)).await.unwrap();
                assert_eq!(in_memory.sources.as_deref(), Some("it"), "{kind}");
            }
            assert_eq!(s.files(kind), files, "{kind}");
            assert_eq!(s.stored_ratings(kind).await, row, "{kind}");
        }
    }
}

/// MDBList doesn't have the title any more, so the badge has to go.
#[tokio::test]
async fn title_missing_from_mdblist_is_not_a_failure() {
    let s = Server::start(false).await;
    s.get("poster", "").await;
    s.make_stale("poster");
    let files = s.files("poster");
    s.state.ratings_cache.invalidate_all();
    s.mdblist.status.store(404, Ordering::SeqCst);
    s.get("poster", "").await;
    assert_ne!(s.files("poster"), files, "refreshed");
    assert_eq!(s.stored_ratings("poster").await.unwrap().0, "t");
}

/// A provider that always fails must not block refreshes of images that never
/// had its badges.
#[tokio::test]
async fn failure_that_loses_nothing_does_not_stop_a_refresh() {
    for kind in KINDS {
        let s = Server::start(false).await;
        s.set_ratings(false, true).await;
        s.get(kind, "").await;
        assert_eq!(s.badges_on_disk(kind), ["t"], "{kind}");
        s.make_stale(kind);
        let row = s.expire_stored_ratings(kind).await;
        let files = s.files(kind);
        s.get(kind, "").await;
        assert_eq!(s.badges_on_disk(kind), ["t"], "{kind}");
        assert_ne!(s.files(kind), files, "{kind}: refreshed");
        assert_ne!(s.stored_ratings(kind).await, row, "{kind}");
    }
}

/// With no image to fall back on, one is rendered with the badges there are. It
/// must not take the place of the complete one.
#[tokio::test]
async fn image_not_rendered_before_is_cached_under_the_badges_it_has() {
    for kind in KINDS {
        let s = Server::start(false).await;
        s.set_ratings(true, false).await;
        s.get(kind, "").await;
        s.make_stale(kind);
        let row = s.expire_stored_ratings(kind).await;
        let files = s.files(kind);
        s.set_ratings(false, true).await;

        let variant = "badge_size=xl";
        let rendered = s.get(kind, variant).await;
        assert_eq!(s.get(kind, variant).await, rendered, "{kind}");
        let mut added = s.files(kind);
        for (key, old) in &files {
            assert_eq!(added.remove(key).as_ref(), Some(old), "{kind}: {key}");
        }
        assert_eq!(added.len(), 1, "{kind}: {:?}", added.keys());
        assert!(added.keys().all(|k| k.contains("@t.")), "{kind}: {:?}", added.keys());
        assert_eq!(s.stored_ratings(kind).await, row, "{kind}");
    }
}

/// There are no files, but the stored ratings are kept, and so is an image that
/// is still in memory.
#[tokio::test]
async fn external_cache_only_keeps_stored_ratings() {
    let s = Server::start(true).await;
    s.set_ratings(true, false).await;
    let complete = s.get("poster", "").await;
    let row = s.expire_stored_ratings("poster").await;
    s.set_ratings(false, true).await;
    assert_eq!(s.get("poster", "").await, complete);

    s.state.image_mem_cache.invalidate_all();
    s.state.image_inflight.invalidate_all();
    assert_ne!(s.get("poster", "").await, complete);
    assert_eq!(s.stored_ratings("poster").await, row);

    // Complete again as soon as the ratings are.
    s.set_ratings(true, false).await;
    assert_eq!(s.get("poster", "").await, complete);
    assert_eq!(s.stored_ratings("poster").await.unwrap().0, "it");
    assert!(s.files("poster").is_empty());
}

/// The title can't even be looked up, be it in the background or by the request itself.
/// The refresh this sets off fails as well, and changes nothing.
#[tokio::test]
async fn failed_title_lookup_serves_the_existing_image() {
    for kind in KINDS {
        for is_known in [true, false] {
            let s = Server::start(false).await;
            s.set_ratings(true, false).await;
            s.get(kind, "").await;
            s.make_stale(kind);
            let row = s.expire_stored_ratings(kind).await;
            let (files, image_rows) = (s.files(kind), s.image_rows().await);
            if !is_known {
                s.forget_sources(kind).await;
            }
            // A 503 is retried, which takes time; a 401 is not.
            s.break_tmdb(if kind == "poster" { 503 } else { 401 });
            assert_eq!(s.get(kind, "").await, OLD, "{kind}");
            assert_eq!(s.files(kind), files, "{kind}");
            assert_eq!(s.image_rows().await, image_rows, "{kind}");
            assert_eq!(s.stored_ratings(kind).await, row, "{kind}");

            // The next request answers without another lookup.
            s.tmdb.calls.store(0, Ordering::SeqCst);
            assert_eq!(s.get(kind, "").await, OLD, "{kind}");
            assert_eq!(s.tmdb.calls.load(Ordering::SeqCst), 0, "{kind}");

            s.state.available_ratings_cache.invalidate_all();
            assert_ne!(s.request(kind, "badge_size=xl").await.0, StatusCode::OK, "{kind}: never rendered");
        }
    }
}

/// TMDB answers that it doesn't have the title: that is no outage. The request that
/// found the stored ratings expired didn't wait for this answer, but later ones get it.
#[tokio::test]
async fn title_missing_from_tmdb_is_still_not_found() {
    for kind in KINDS {
        let s = Server::start(false).await;
        s.set_ratings(true, false).await;
        s.get(kind, "").await;
        s.make_stale(kind);
        s.expire_stored_ratings(kind).await;
        s.break_tmdb(404);
        assert_eq!(s.get(kind, "").await, OLD, "{kind}");
        for _ in 0..2 {
            assert_eq!(s.request(kind, "").await.0, StatusCode::NOT_FOUND, "{kind}");
        }
    }
}

/// If the stored ratings can't be read, it isn't known whether badges are missing.
/// That must not be taken for a title without stored ratings.
#[tokio::test]
async fn unreadable_stored_ratings_are_not_overwritten() {
    let s = Server::start(false).await;
    s.set_ratings(true, false).await;
    s.get("poster", "").await;
    s.make_stale("poster");
    let files = s.files("poster");
    let row = s.stored_ratings("poster").await;
    s.set_ratings(false, true).await;

    // In the background: the sources are still in memory.
    s.exec("ALTER TABLE available_ratings RENAME TO unreadable").await;
    assert_eq!(s.get("poster", "").await, OLD);
    assert_eq!(s.files("poster"), files);
    let in_memory = s.state.available_ratings_cache.get(SERIES).await.unwrap();
    assert_eq!(in_memory.sources.as_deref(), Some("it"));

    // In a request: an image is made with the badges there are, beside the other.
    s.state.available_ratings_cache.invalidate_all();
    s.get("poster", "").await;
    assert_eq!(s.badges_on_disk("poster"), ["it", "t"]);
    let in_memory = s.state.available_ratings_cache.get(SERIES).await;
    assert_eq!(in_memory.and_then(|e| e.sources), None);

    // The next request finds the complete one again.
    s.exec("ALTER TABLE unreadable RENAME TO available_ratings").await;
    assert_eq!(s.get("poster", "").await, OLD);
    assert_eq!(s.stored_ratings("poster").await, row);
}

// --- expired stored ratings ---

#[tokio::test]
async fn expired_ratings_do_not_hold_up_a_cached_image() {
    for kind in KINDS {
        let s = Server::start(false).await;
        s.with_expired_ratings(kind, true).await;
        let (row, files) = (s.stored_ratings(kind).await, s.files(kind));
        s.slow_down_tmdb();
        assert_eq!(s.answer(kind, "").await, (StatusCode::OK, OLD.to_vec()), "{kind}");
        assert!(s.state.refresh_locks.iter().next().is_some(), "{kind}: the lookup is still under way");
        assert_eq!(s.stored_ratings(kind).await, row, "{kind}");

        s.background_work().await;
        assert_ne!(s.files(kind), files, "{kind}: refreshed");
        assert_eq!(s.badges_on_disk(kind), [complete_badges(kind)], "{kind}");
        assert_ne!(s.stored_ratings(kind).await, row, "{kind}");
        assert_eq!(s.is_marked_expired(kind).await, Some(false), "{kind}");
        assert_ne!(s.get(kind, "").await, OLD, "{kind}");
        assert_eq!(s.totals().await, (2, 0, 1), "{kind}");
    }
}

/// Nothing about the image itself says that a refresh is due.
#[tokio::test]
async fn expired_ratings_of_a_fresh_image_are_refreshed_alone() {
    for kind in KINDS {
        let s = Server::start(false).await;
        s.with_expired_ratings(kind, false).await;
        let (row, image_rows) = (s.stored_ratings(kind).await, s.image_rows().await);
        assert_eq!(s.get(kind, "").await, OLD, "{kind}");
        let renewed = s.stored_ratings(kind).await;
        assert_ne!(renewed, row, "{kind}");
        assert_eq!(renewed.unwrap().0, "it", "{kind}");
        assert_eq!(s.is_marked_expired(kind).await, Some(false), "{kind}");
        assert_eq!(s.get(kind, "").await, OLD, "{kind}");
        assert_eq!(s.image_rows().await, image_rows, "{kind}");
        assert_eq!(s.totals().await, (2, 0, 0), "{kind}: no render to count");
    }
}

/// The new image has another cache key. It is there by the time requests look for it.
#[tokio::test]
async fn new_sources_are_picked_up_from_an_expired_row() {
    for kind in KINDS {
        for stale in [false, true] {
            let s = Server::start(false).await;
            s.with_expired_ratings(kind, stale).await;
            s.set_ratings(false, false).await;
            assert_eq!(s.get(kind, "").await, OLD, "{kind}");
            assert_eq!(s.badges_on_disk(kind), [complete_badges(kind), "t"], "{kind}");
            assert_eq!(s.stored_ratings(kind).await.unwrap().0, "t", "{kind}");
            let new = s.get(kind, "").await;
            assert_ne!(new, OLD, "{kind}");
            assert!(s.files(kind).iter().any(|(key, file)| key.contains("@t.") && *file == new), "{kind}");
            assert_eq!(s.totals().await, (2, 0, 1), "{kind}");
        }
    }
}

/// The image that the new sources call for is there already, from when the title had
/// them before.
#[tokio::test]
async fn image_for_new_sources_is_only_rendered_if_stale() {
    for kind in KINDS {
        for stale in [false, true] {
            let s = Server::start(false).await;
            s.with_expired_ratings(kind, false).await;
            let key = s.files(kind).into_keys().next().unwrap();
            let new_key = key.replace(&format!("@{}.", complete_badges(kind)), "@t.");
            assert_ne!(new_key, key, "{kind}");
            let new = s.path(kind, &new_key);
            write_stale(&new);
            let existing: &[u8] = b"the image for the new sources";
            if !stale {
                std::fs::write(&new, existing).unwrap();
            }
            s.set_ratings(false, false).await;

            assert_eq!(s.get(kind, "").await, OLD, "{kind}");
            assert_eq!(s.stored_ratings(kind).await.unwrap().0, "t", "{kind}");
            let served = s.get(kind, "").await;
            assert_eq!(std::fs::read(&new).unwrap(), served, "{kind}");
            if stale {
                assert_ne!(served, OLD, "{kind}");
            } else {
                assert_eq!(served, existing, "{kind}");
            }
            assert_eq!(s.totals().await, (2, 0, stale as i64), "{kind}");
        }
    }
}

/// With a ratings order that doesn't name all sources, the stored ones still tell where
/// the image with a title's badges is.
#[tokio::test]
async fn refresh_reaches_the_served_image_for_any_ratings_order() {
    use RatingSource::{Imdb, Letterboxd, Tmdb};
    for kind in KINDS {
        for order in ["", "imdb"] {
            let query = &format!("ratings_limit=2&ratings_order={order}");
            let s = Server::start(false).await;
            s.set_sources(&[Imdb, Letterboxd], false).await;
            s.get(kind, query).await;
            assert_eq!(s.badges_on_disk(kind), ["il"], "{kind} {order:?}");
            s.make_stale(kind);
            s.expire_stored_ratings(kind).await;

            // The new source pushes the last badge out.
            s.set_sources(&[Imdb, Tmdb, Letterboxd], false).await;
            assert_eq!(s.get(kind, query).await, OLD, "{kind} {order:?}");
            assert_eq!(s.badges_on_disk(kind), ["il", "it"], "{kind} {order:?}");
            assert_eq!(s.stored_ratings(kind).await.unwrap().0, "ilt", "{kind} {order:?}");
            assert_ne!(s.get(kind, query).await, OLD, "{kind} {order:?}: the new image is served");

            // And it is kept up to date.
            let key = s.files(kind).into_keys().find(|key| key.contains("@it.")).unwrap();
            write_stale(&s.path(kind, &key));
            s.state.image_mem_cache.invalidate_all();
            assert_eq!(s.get(kind, query).await, OLD, "{kind} {order:?}");
            assert_ne!(s.get(kind, query).await, OLD, "{kind} {order:?}: refreshed");

            // Finding it takes no lookup.
            s.state.id_cache.invalidate_all();
            s.tmdb.calls.store(0, Ordering::SeqCst);
            s.get(kind, query).await;
            assert_eq!(s.tmdb.calls.load(Ordering::SeqCst), 0, "{kind} {order:?}");
        }
    }
}

/// The ID of an episode can come to stand for a series. The series' poster must not
/// take the place of the episode's image.
#[tokio::test]
async fn refresh_of_an_episode_only_accepts_an_episode() {
    for stale in [false, true] {
        let s = Server::start(false).await;
        s.with_expired_ratings("episode", stale).await;
        let (row, files, image_rows) = (s.stored_ratings("episode").await, s.files("episode"), s.image_rows().await);
        s.set_ratings(false, false).await;
        s.drop_episode().await;
        assert_eq!(s.get("episode", "").await, OLD);
        assert_eq!(s.request("episode", "").await.0, StatusCode::BAD_REQUEST);
        assert_eq!(s.files("episode"), files);
        assert_eq!(s.image_rows().await, image_rows);
        assert_eq!(s.stored_ratings("episode").await, row);
    }

    // The same if only the image is due.
    let s = Server::start(false).await;
    s.set_ratings(true, false).await;
    s.get("episode", "").await;
    s.make_stale("episode");
    let (row, files) = (s.age_stored_ratings("episode", 100).await, s.files("episode"));
    s.drop_episode().await;
    assert_eq!(s.get("episode", "").await, OLD);
    assert_eq!(s.files("episode"), files);
    assert_eq!(s.stored_ratings("episode").await, row);
}

/// While the new image can't be made, the old one stays in use.
#[tokio::test]
async fn sources_are_not_stored_before_their_image_exists() {
    let s = Server::start(false).await;
    s.with_expired_ratings("poster", false).await;
    let row = s.stored_ratings("poster").await;
    s.set_ratings(false, false).await;
    // The artwork is broken.
    let base = s.dir.path().join("base/posters/w780/poster.jpg");
    assert!(base.exists());
    std::fs::write(base, b"broken").unwrap();
    for _ in 0..3 {
        assert_eq!(s.get("poster", "").await, OLD);
    }
    assert_eq!(s.stored_ratings("poster").await, row);
    assert_eq!(s.totals().await, (3, 0, 0));
}

#[tokio::test]
async fn copies_under_other_ids_follow_new_sources() {
    let s = Server::start(false).await;
    let resolved = ResolvedId {
        imdb_id: Some("tt0903747".into()),
        tmdb_id: 1396,
        tvdb_id: None,
        media_type: MediaType::Tv,
        poster_path: Some("/poster.jpg".into()),
        release_date: Some(RELEASE_DATE.into()),
        episode: None,
    };
    s.state.id_cache.insert(SERIES.into(), resolved).await;
    s.set_ratings(true, false).await;
    s.get("poster", "").await;
    s.expire_stored_ratings("poster").await;
    s.set_ratings(false, false).await;
    s.get("poster", "").await;
    let files = s.files("poster");
    let copy = |badges| files.iter().find(|(key, _)| key.starts_with(&format!("imdb/tt0903747@{badges}.")));
    let own = files.iter().find(|(key, _)| key.starts_with(&format!("{SERIES}@t."))).unwrap();
    assert_eq!(copy("t").unwrap().1, own.1);
    assert_ne!(copy("it").unwrap().1, own.1, "the copy with the old badges isn't overwritten");
}

#[tokio::test]
async fn concurrent_requests_start_one_refresh() {
    for stale in [false, true] {
        let s = Server::start(false).await;
        s.with_expired_ratings("poster", stale).await;
        s.state.ratings_cache.invalidate_all();
        s.slow_down_tmdb();
        s.mdblist.calls.store(0, Ordering::SeqCst);
        let mut requests = tokio::task::JoinSet::new();
        let s = Arc::new(s);
        for _ in 0..20 {
            let s = s.clone();
            requests.spawn(async move { s.answer("poster", "").await });
        }
        while let Some(answer) = requests.join_next().await {
            assert_eq!(answer.unwrap(), (StatusCode::OK, OLD.to_vec()));
        }
        assert_eq!(s.state.refresh_locks.iter().count(), 1);
        s.background_work().await;
        s.get("poster", "").await;
        assert_eq!(s.mdblist.calls.load(Ordering::SeqCst), 1);
        // The title and its rating.
        assert_eq!(s.tmdb.calls.load(Ordering::SeqCst), 2);
        assert_eq!(s.totals().await, (21, 0, stale as i64));
    }
}

/// After a failed lookup, the next one waits until the sources leave memory.
#[tokio::test]
async fn failing_lookup_is_not_repeated_by_every_request() {
    for stale in [false, true] {
        let s = Server::start(false).await;
        s.with_expired_ratings("poster", stale).await;
        let row = s.stored_ratings("poster").await;
        s.break_tmdb(401);
        s.tmdb.calls.store(0, Ordering::SeqCst);
        for _ in 0..5 {
            assert_eq!(s.get("poster", "").await, OLD);
        }
        assert_eq!(s.tmdb.calls.load(Ordering::SeqCst), 1);
        assert_eq!(s.stored_ratings("poster").await, row);

        s.state.available_ratings_cache.invalidate_all();
        s.break_tmdb(200);
        s.get("poster", "").await;
        assert_ne!(s.stored_ratings("poster").await, row, "tried again");
    }
}

/// There is nothing to serve meanwhile.
#[tokio::test]
async fn missing_image_still_waits_for_the_lookup() {
    for kind in KINDS {
        let s = Server::start(false).await;
        s.with_expired_ratings(kind, true).await;
        std::fs::remove_dir_all(s.dir.path().join(format!("{kind}s"))).unwrap();
        s.state.image_inflight.invalidate_all();
        s.slow_down_tmdb();
        let start = Instant::now();
        let (status, _) = s.answer(kind, "").await;
        assert_eq!(status, StatusCode::OK, "{kind}");
        assert!(start.elapsed() >= Duration::from_millis(500), "{kind}");
        assert_eq!(s.is_marked_expired(kind).await, Some(false), "{kind}");
        s.background_work().await;
        assert_eq!(s.totals().await, (0, 1, 0), "{kind}");
    }
}

#[tokio::test]
async fn expired_ratings_do_not_matter_without_ratings() {
    let s = Server::start(false).await;
    let first = s.get("poster", "ratings_limit=0").await;
    s.exec(&format!("INSERT INTO available_ratings (id_key, sources, updated_at) VALUES ('{SERIES}', 'it', 1)")).await;
    s.tmdb.calls.store(0, Ordering::SeqCst);
    s.state.id_cache.invalidate_all();
    assert_eq!(s.get("poster", "ratings_limit=0").await, first);
    assert_eq!(s.tmdb.calls.load(Ordering::SeqCst), 0);
    assert_eq!(s.stored_ratings("poster").await, Some(("it".into(), 1)));
}

/// The image is only in memory, and the title's sources change.
#[tokio::test]
async fn external_cache_only_serves_from_memory_despite_expired_ratings() {
    let s = Server::start(true).await;
    s.set_ratings(true, false).await;
    let old = s.get("poster", "").await;
    s.expire_stored_ratings("poster").await;
    s.set_ratings(false, false).await;
    s.slow_down_tmdb();
    let start = Instant::now();
    assert_eq!(s.answer("poster", "").await, (StatusCode::OK, old.clone()));
    assert!(start.elapsed() < Duration::from_millis(500));
    s.background_work().await;
    assert_ne!(s.get("poster", "").await, old);
    assert_eq!(s.stored_ratings("poster").await.unwrap().0, "t");
    assert_eq!(s.totals().await, (2, 1, 1));
    assert!(s.files("poster").is_empty());
}

/// Both images are in memory, so the change of sources takes no render.
#[tokio::test]
async fn external_cache_only_keeps_an_image_for_new_sources() {
    let s = Server::start(true).await;
    s.set_ratings(false, false).await;
    let new = s.get("poster", "").await;
    s.set_ratings(true, false).await;
    s.forget_sources("poster").await;
    let old = s.get("poster", "").await;
    assert_ne!(new, old);
    assert_eq!(s.totals().await, (0, 2, 0));

    s.expire_stored_ratings("poster").await;
    s.set_ratings(false, false).await;
    assert_eq!(s.get("poster", "").await, old);
    assert_eq!(s.stored_ratings("poster").await.unwrap().0, "t");
    assert_eq!(s.get("poster", "").await, new);
    assert_eq!(s.totals().await, (2, 2, 0));
}

/// The CDN may keep it as long as any other image of the title.
#[tokio::test]
async fn cdn_address_with_expired_ratings() {
    let s = Server::start_with(common::TestAppOptions { enable_cdn_redirects: true, ..Default::default() }).await;
    s.set_ratings(true, false).await;
    let get = async |uri: &str| {
        let req = Request::builder().uri(uri).body(Body::empty()).unwrap();
        s.app.clone().oneshot(req).await.unwrap()
    };
    let redirect = get(&format!("/t0-free-rpdb/{}.jpg", SERIES.replace('/', "/poster-default/"))).await;
    assert_eq!(redirect.status(), StatusCode::FOUND);
    let address = redirect.headers()["location"].to_str().unwrap().to_string();
    let fresh = get(&address).await.headers()["cache-control"].clone();
    s.background_work().await;
    s.make_stale("poster");
    let row = s.expire_stored_ratings("poster").await;
    s.slow_down_tmdb();

    let res = get(&address).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()["cache-control"], fresh);
    assert_eq!(axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap(), OLD);
    s.background_work().await;
    assert_ne!(s.stored_ratings("poster").await, row);
}

/// A refresh that fails after the title was purged must not bring back its sources.
#[tokio::test]
async fn purge_during_a_failing_refresh() {
    use axum::extract::Query;
    use openposterdb_api::handlers::admin;
    let s = Server::start(false).await;
    s.with_expired_ratings("poster", false).await;
    s.slow_down_tmdb();
    s.tmdb.status.store(401, Ordering::SeqCst);
    assert_eq!(s.answer("poster", "").await.1, OLD);
    let path = SERIES.split_once('/').map(|(id_type, id)| (id_type.to_string(), id.to_string())).unwrap();
    let query = Query(admin::PurgeQuery { scope: admin::PurgeScope::Title });
    let _ = admin::purge_poster(State(s.state.clone()), UrlPath(path), query).await.unwrap();
    assert!(s.state.refresh_locks.iter().next().is_some(), "still under way");
    s.background_work().await;
    assert_eq!(s.is_marked_expired("poster").await, None);
    assert_eq!(s.stored_ratings("poster").await, None);
    assert!(s.files("poster").is_empty());
}
