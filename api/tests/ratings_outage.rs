//! When a ratings provider fails, a title's ratings come back without the badges
//! it supplies. An image that already shows them must not be replaced by, or
//! passed over for, one that doesn't. Nor must it give way to an error when TMDB
//! can't be asked about the title.
//!
//! Requests go through the app router. TMDB (API and image CDN) and MDBList are a
//! local mock; any other request is refused. Failed MDBList calls are retried
//! after two seconds, so most tests put the result of a failure straight into
//! the ratings cache.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU16, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use axum::body::Body;
use axum::extract::{Path as UrlPath, State};
use axum::http::{Request, StatusCode};
use axum::middleware::{from_fn_with_state, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Json;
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

/// The status an API answers with, and how often it was asked.
#[derive(Clone)]
struct Api {
    status: Arc<AtomicU16>,
    calls: Arc<AtomicUsize>,
}

impl Api {
    fn working() -> Self {
        Self { status: Arc::new(AtomicU16::new(200)), calls: Default::default() }
    }
}

async fn answer(State(api): State<Api>, req: Request<Body>, next: Next) -> Response {
    api.calls.fetch_add(1, Ordering::SeqCst);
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
        let dir = tempfile::tempdir().unwrap();
        let (_app, state) = common::setup_test_app_with_options(common::TestAppOptions {
            cache_dir_override: Some(dir.path().to_string_lossy().into_owned()),
            external_cache_only,
            free_key_enabled: Some(true),
            disable_fanart: true,
            ..Default::default()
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
        let (id_type, value) = id_of(kind).split_once('/').unwrap();
        let ext = if kind == "logo" { "png" } else { "jpg" };
        let uri = format!("/t0-free-rpdb/{id_type}/{kind}-default/{value}.{ext}?{query}");
        let req = Request::builder().uri(&uri).body(Body::empty()).unwrap();
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();

        let start = Instant::now();
        while self.state.refresh_locks.iter().next().is_some() || self.state.cross_id_semaphore.available_permits() < 8 {
            assert!(start.elapsed() < Duration::from_secs(30), "{uri}: background work did not finish");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        (status, body.to_vec())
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
        let badge = |source, value: &str| RatingBadge { source, value: value.into() };
        let mut badges = vec![badge(RatingSource::Tmdb, "84%")];
        if imdb {
            badges.insert(0, badge(RatingSource::Imdb, "9.5"));
        }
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
        let ext = if kind == "logo" { "png" } else { "jpg" };
        let path = self.dir.path().join(format!("{kind}s/{}.{ext}", files.keys().next().unwrap()));
        std::fs::write(&path, OLD).unwrap();
        let old = SystemTime::now() - Duration::from_secs(10 * 24 * 3600);
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(old).unwrap();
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

/// The stored ratings have expired too, so the request itself looks them up.
#[tokio::test]
async fn request_with_expired_ratings_serves_the_existing_image() {
    for kind in KINDS {
        let s = Server::start(false).await;
        s.set_ratings(true, false).await;
        s.get(kind, "").await;
        s.make_stale(kind);
        let row = s.expire_stored_ratings(kind).await;
        let files = s.files(kind);
        s.set_ratings(false, true).await;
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

/// A title gets its first Letterboxd rating. The key of the stale image is the same
/// for both Letterboxd scales, so the new image must not be stored under it, nor
/// under that key for the title's other IDs.
#[tokio::test]
async fn refresh_with_other_badges_is_cached_under_those_badges() {
    // By default an episode shows a single badge.
    let (five, ten) = ("ratings_limit=3", "ratings_limit=3&letterboxd_ten_point=true");
    for kind in KINDS {
        let s = Server::start(false).await;
        s.set_ratings(true, false).await;
        s.get(kind, five).await;
        s.make_stale(kind);
        s.age_stored_ratings(kind, 100).await;
        let old_key = s.files(kind).into_keys().next().unwrap();

        let badge = |source, value: &str| RatingBadge { source, value: value.into() };
        let badges = vec![
            badge(RatingSource::Imdb, "9.5"),
            badge(RatingSource::Tmdb, "84%"),
            badge(RatingSource::Letterboxd, "3.6"),
        ];
        let result = RatingsResult { badges, imdb_id: Some("tt0903747".into()), ..Default::default() };
        for key in ["1396/tv", "1396/episode/S1E1"] {
            s.state.ratings_cache.insert(key.into(), result.clone()).await;
        }
        assert_eq!(s.get(kind, ten).await, OLD, "{kind}");

        let mut files = s.files(kind);
        assert!(files.remove(&old_key).as_deref() == Some(OLD), "{kind}: new image under the old key");
        assert_eq!(files.len(), 2, "{kind}, with the copy for the IMDb ID: {:?}", files.keys());
        assert!(files.keys().any(|k| k.starts_with("imdb/tt0903747")), "{kind}: {:?}", files.keys());
        for key in files.keys() {
            assert!(key.contains(".lb10"), "{kind}: {key}");
            assert!(s.image_rows().await.contains_key(key), "{kind}: {key}");
        }

        // The next requests get the new image, each with its own scale.
        let ten_point = s.get(kind, ten).await;
        assert!(files.values().all(|f| *f == ten_point), "{kind}");
        let five_point = s.get(kind, five).await;
        assert!(five_point != OLD && five_point != ten_point, "{kind}");
    }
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

/// The title can't even be looked up. The refresh this sets off fails as well, and
/// changes nothing.
#[tokio::test]
async fn failed_title_lookup_serves_the_existing_image() {
    for kind in KINDS {
        let s = Server::start(false).await;
        s.set_ratings(true, false).await;
        s.get(kind, "").await;
        s.make_stale(kind);
        let row = s.expire_stored_ratings(kind).await;
        let (files, image_rows) = (s.files(kind), s.image_rows().await);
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

/// TMDB answers that it doesn't have the title: that is no outage.
#[tokio::test]
async fn title_missing_from_tmdb_is_still_not_found() {
    for kind in KINDS {
        let s = Server::start(false).await;
        s.set_ratings(true, false).await;
        s.get(kind, "").await;
        s.make_stale(kind);
        s.expire_stored_ratings(kind).await;
        s.break_tmdb(404);
        assert_eq!(s.request(kind, "").await.0, StatusCode::NOT_FOUND, "{kind}");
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
