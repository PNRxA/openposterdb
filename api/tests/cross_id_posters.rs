//! An image rendered for one ID of a title is also cached under the title's
//! other IDs. Those copies must sit under the same key with only the ID swapped:
//! a German or textless poster stored under another ID's *default* key would be
//! served to everyone asking for the default poster.
//!
//! Requests go through the app router. TMDB and fanart.tv (APIs and image CDNs)
//! are a local mock; any other request is refused. Each poster variant has its
//! own solid colour, so the pixels show which one was served.
//!
//! One thing is seeded: TMDB's `/find` doesn't report a series' TVDB ID when
//! asked by IMDb ID. In production that comes with MDBList's ratings. There
//! is no mock of MDBList here, so for IMDb requests the ratings cache is
//! pre-filled with what it would have added. The same goes for the movie, whose
//! TVDB ID must not be used.
//!
//! The last tests use the same mock to check when a title's images are refreshed,
//! which depends on its release date.

mod common;

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use axum::body::Body;
use axum::extract::{Path as UrlPath, Query};
use axum::http::{Request, StatusCode};
use axum::routing::get;
use axum::Json;
use openposterdb_api::cache::{self, MemCacheEntry};
use openposterdb_api::entity::{available_ratings, image_meta};
use openposterdb_api::services::db;
use openposterdb_api::services::fanart::FanartClient;
use openposterdb_api::services::ratings::{RatingBadge, RatingSource, RatingsResult};
use openposterdb_api::services::tmdb::TmdbClient;
use openposterdb_api::AppState;
use sea_orm::sea_query::Expr;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::{json, Value};
use tower::ServiceExt;

/// The same series, and the same episode, by each ID type.
const SERIES: [&str; 3] = ["imdb/tt0903747", "tmdb/series-1396", "tvdb/81189"];
const EPISODE: [&str; 3] = ["imdb/tt0959621", "tmdb/episode-1396-S1E1", "tvdb/349232"];
/// A movie, by the IDs its images are cached under.
const MOVIE: [&str; 2] = ["imdb/tt0133093", "tmdb/movie-603"];

/// Everything after the variant in a poster's cache key, under default settings
/// and with a TMDB rating only.
const POSTER_SUFFIX: &str = "@t.pbc.sh.lo.dh.bm.shr.bgd.zm";

/// Never released, so a cached image goes stale after a day.
const UNRELEASED: &str = "2099-01-01";

const HOUR: u64 = 3600;
const DAY: u64 = 24 * HOUR;

struct Variant {
    query: &'static str,
    /// Token between the ID and [`POSTER_SUFFIX`].
    token: &'static str,
    colour: &'static str,
}
const DEFAULT: Variant = Variant { query: "", token: "", colour: "default" };
const VARIANTS: [Variant; 3] = [
    Variant { query: "lang=de", token: "_t_de", colour: "de" },
    Variant { query: "textless=true", token: "_t_tl", colour: "textless" },
    Variant { query: "lang=de&textless=true", token: "_t_de_tl", colour: "de-textless" },
];

const COLOURS: [(&str, [u8; 3]); 5] = [
    ("default", [200, 30, 30]),
    ("de", [30, 200, 30]),
    ("textless", [30, 30, 200]),
    ("de-textless", [200, 200, 30]),
    // What a cached file is replaced with to recognise it later.
    ("old", [30, 200, 200]),
];

fn solid(rgb: [u8; 3], (w, h): (u32, u32), format: image::ImageFormat) -> Vec<u8> {
    let img = image::RgbImage::from_pixel(w, h, image::Rgb(rgb));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img).write_to(&mut out, format).unwrap();
    out.into_inner()
}

/// The image called `name`. Its width is that of a rendered Medium image, so
/// that rendering skips the resize, which is slow in debug builds.
fn jpeg(name: &str) -> Vec<u8> {
    let rgb = COLOURS.iter().find(|c| c.0 == name).map_or([128; 3], |c| c.1);
    let size = match name {
        "backdrop" => (1920, 1080),
        "still" => (780, 439),
        _ => (580, 870),
    };
    solid(rgb, size, image::ImageFormat::Jpeg)
}

/// Name of the poster these bytes show, judged by the centre pixel.
fn colour(bytes: &[u8]) -> String {
    let img = image::load_from_memory(bytes).unwrap().to_rgb8();
    let px = img.get_pixel(img.width() / 2, img.height() / 2).0;
    COLOURS
        .iter()
        .find(|(_, rgb)| px.iter().zip(rgb).all(|(a, b)| a.abs_diff(*b) < 40))
        .map_or_else(|| format!("{px:?}"), |c| c.0.to_string())
}

/// TMDB and fanart.tv, with everything released on `release_date`. Returns the
/// base URL and the number of image downloads.
async fn mock_upstream(release_date: &str) -> (String, Arc<AtomicUsize>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let downloads = Arc::new(AtomicUsize::new(0));
    let counter = downloads.clone();
    let assets = format!("{base}/t/p/fanart");
    let [find_date, series_date, episode_date] = [(); 3].map(|()| release_date.to_string());
    let app = axum::Router::new()
        .route(
            "/find/{id}",
            get(move |UrlPath(id): UrlPath<String>| async move {
                Json(match id.as_str() {
                    "tt0903747" | "81189" => json!({"tv_results": [{"id": 1396, "poster_path": "/default.jpg", "first_air_date": find_date}]}),
                    "tt0959621" | "349232" => json!({"tv_episode_results": [{"show_id": 1396, "season_number": 1, "episode_number": 1, "still_path": "/still.jpg"}]}),
                    "tt0133093" => json!({"movie_results": [{"id": 603, "poster_path": "/default.jpg", "release_date": find_date}]}),
                    _ => json!({}),
                })
            }),
        )
        .route(
            "/tv/1396",
            get(move || async move {
                Json(json!({
                    "poster_path": "/default.jpg", "first_air_date": series_date, "vote_average": 8.4,
                    "external_ids": {"imdb_id": "tt0903747", "tvdb_id": 81189}
                }))
            }),
        )
        .route(
            "/tv/1396/season/1/episode/1",
            get(move || async move {
                Json(json!({
                    "still_path": "/still.jpg", "air_date": episode_date, "vote_average": 8.4,
                    "external_ids": {"imdb_id": "tt0959621", "tvdb_id": 349232}
                }))
            }),
        )
        .route(
            "/tv/1396/images",
            get(|Query(q): Query<HashMap<String, String>>| async move {
                let langs = &q["include_image_language"];
                // Really the same art for every language; it differs here so that
                // "textless" and "German, textless" can be told apart.
                let textless = if langs == "de,null" { "/de-textless.jpg" } else { "/textless.jpg" };
                let img = |path: &str, lang: Value| json!({"file_path": path, "iso_639_1": lang, "vote_average": 5.0, "aspect_ratio": 0.667});
                let mut posters = vec![img(textless, Value::Null)];
                let mut logos = vec![];
                if langs == "de,null" {
                    posters.push(img("/de.jpg", json!("de")));
                    logos.push(img("/logo.png", json!("de")));
                }
                Json(json!({"posters": posters, "logos": logos, "backdrops": [img("/backdrop.jpg", Value::Null)]}))
            }),
        )
        // fanart.tv: a German and a textless poster, and an English logo.
        .route(
            "/fanart/tv/81189",
            get(move || async move {
                let art = |id: &str, file: &str, lang: &str| json!({"id": id, "url": format!("{assets}/{file}"), "lang": lang, "likes": "1"});
                Json(json!({
                    "tvposter": [art("1", "a.jpg", "de"), art("2", "b.jpg", "00")],
                    "hdtvlogo": [art("3", "c.png", "en")]
                }))
            }),
        )
        .route(
            "/t/p/{size}/{file}",
            get(move |UrlPath((_, file)): UrlPath<(String, String)>| async move {
                counter.fetch_add(1, Ordering::SeqCst);
                match file.strip_suffix(".jpg") {
                    Some(name) => jpeg(name),
                    None => solid([128; 3], (780, 200), image::ImageFormat::Png),
                }
            }),
        );
    tokio::spawn(axum::serve(listener, app).into_future());
    (base, downloads)
}

struct Server {
    app: axum::Router,
    state: Arc<AppState>,
    downloads: Arc<AtomicUsize>,
    dir: tempfile::TempDir,
}

impl Server {
    /// `first_id` is the ID the test requests first (see the note on MDBList).
    async fn start(first_id: &str, external_cache_only: bool) -> Self {
        Self::start_released(UNRELEASED, first_id, external_cache_only).await
    }

    async fn start_released(release_date: &str, first_id: &str, external_cache_only: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (_app, state) = common::setup_test_app_with_options(common::TestAppOptions {
            cache_dir_override: Some(dir.path().to_string_lossy().into_owned()),
            external_cache_only,
            free_key_enabled: Some(true),
            disable_fanart: true,
            ..Default::default()
        })
        .await;
        let (base, downloads) = mock_upstream(release_date).await;
        let proxy = reqwest::Proxy::custom(|url| (url.host_str() != Some("127.0.0.1")).then_some("http://127.0.0.1:9"));
        let http = reqwest::Client::builder().proxy(proxy).build().unwrap();
        let mut st = (*state).clone();
        st.tmdb = TmdbClient::new("test".into(), http.clone())
            .with_api_base(&base)
            .with_image_base(&format!("{base}/t/p"));
        st.fanart = Some(FanartClient::new("test".into(), http).with_api_base(&format!("{base}/fanart")));
        let from_mdblist = [(SERIES[0], "1396/tv", 81189), (MOVIE[0], "603/movie", 169)];
        if let Some((_, ratings_key, tvdb_id)) = from_mdblist.into_iter().find(|m| m.0 == first_id) {
            let ratings = RatingsResult {
                badges: vec![RatingBadge { source: RatingSource::Tmdb, value: "84%".into() }],
                tvdb_id: Some(tvdb_id),
                ..Default::default()
            };
            st.ratings_cache.insert(ratings_key.into(), ratings).await;
        }
        let state = Arc::new(st);
        Self { app: openposterdb_api::build_app(state.clone()), state, downloads, dir }
    }

    /// Request an image, then wait until everything it set off in the background
    /// is done. A refresh holds its lock until its cross-ID writes have started,
    /// and those hold a permit, taken before the response is sent.
    async fn get(&self, kind: &str, id: &str, query: &str) -> Vec<u8> {
        let (id_type, value) = id.split_once('/').unwrap();
        let ext = if kind == "logo" { "png" } else { "jpg" };
        let uri = format!("/t0-free-rpdb/{id_type}/{kind}-default/{value}.{ext}?{query}");
        let req = Request::builder().uri(&uri).body(Body::empty()).unwrap();
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
        assert_eq!(status, StatusCode::OK, "{uri}: {}", String::from_utf8_lossy(&body));

        let start = Instant::now();
        while self.state.refresh_locks.iter().next().is_some() || self.state.cross_id_semaphore.available_permits() < 8 {
            assert!(start.elapsed() < Duration::from_secs(30), "{uri}: background work did not finish");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        body.to_vec()
    }

    async fn poster(&self, id: &str, variant: &Variant) -> Vec<u8> {
        self.get("poster", id, variant.query).await
    }

    fn path(&self, kind: &str, key: &str) -> PathBuf {
        let ext = if kind == "logo" { "png" } else { "jpg" };
        self.dir.path().join(format!("{kind}s/{key}.{ext}"))
    }

    /// Keys of all rendered files of a kind.
    fn files(&self, kind: &str) -> BTreeSet<String> {
        let list = |dir: &Path| -> Vec<PathBuf> {
            std::fs::read_dir(dir).map_or(vec![], |d| d.map(|e| e.unwrap().path()).collect())
        };
        let root = self.dir.path().join(format!("{kind}s"));
        list(&root)
            .iter()
            .flat_map(|d| list(d))
            .map(|f| f.strip_prefix(&root).unwrap().with_extension("").to_string_lossy().into_owned())
            .collect()
    }

    /// Keys of all `image_meta` rows.
    async fn rows(&self) -> BTreeSet<String> {
        let rows = image_meta::Entity::find().all(&self.state.db).await.unwrap();
        rows.into_iter().map(|r| r.cache_key).collect()
    }

    async fn delete_rows(&self) {
        image_meta::Entity::delete_many().exec(&self.state.db).await.unwrap();
    }

    /// Replace a cached file with a recognisable one from ten days ago, and
    /// forget what is held in memory.
    fn make_stale(&self, kind: &str, key: &str) {
        self.make_old(kind, key, 10 * DAY);
    }

    /// Like [`Self::make_stale`], but `age` seconds old.
    fn make_old(&self, kind: &str, key: &str, age: u64) {
        let path = self.path(kind, key);
        assert!(path.exists(), "{key} is not cached");
        std::fs::write(&path, jpeg("old")).unwrap();
        let old = SystemTime::now() - Duration::from_secs(age);
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(old).unwrap();
        self.state.image_mem_cache.invalidate_all();
    }
}

/// `id`'s cache key for a poster variant.
fn key(id: &str, variant: &Variant) -> String {
    format!("{id}{}{POSTER_SUFFIX}", variant.token)
}

fn keys(ids: [&str; 3], variant: &Variant) -> BTreeSet<String> {
    ids.iter().map(|id| key(id, variant)).collect()
}

fn others(id: &str) -> impl Iterator<Item = &'static str> {
    SERIES.into_iter().filter(move |o| *o != id)
}

/// Collects every mismatch, so one failure doesn't hide the remaining cases.
#[derive(Default)]
struct Checks(Vec<String>);

impl Checks {
    fn eq<T: PartialEq + std::fmt::Debug>(&mut self, what: &str, got: T, want: T) {
        if got != want {
            self.0.push(format!("{what}: got {got:?}, want {want:?}"));
        }
    }
    fn finish(self) {
        assert!(self.0.is_empty(), "{} mismatches:\n{}", self.0.len(), self.0.join("\n"));
    }
}

#[tokio::test]
async fn default_poster_is_cached_under_the_known_keys_of_all_ids() {
    let mut checks = Checks::default();
    // Spelled out: these keys are what existing caches hold.
    let expected: BTreeSet<String> = [
        "imdb/tt0903747@t.pbc.sh.lo.dh.bm.shr.bgd.zm",
        "tmdb/series-1396@t.pbc.sh.lo.dh.bm.shr.bgd.zm",
        "tvdb/81189@t.pbc.sh.lo.dh.bm.shr.bgd.zm",
    ]
    .map(String::from)
    .into();
    for id in SERIES {
        let s = Server::start(id, false).await;
        checks.eq(id, colour(&s.poster(id, &DEFAULT).await).as_str(), "default");
        checks.eq(&format!("{id}: files"), s.files("poster"), expected.clone());
        checks.eq(&format!("{id}: rows"), s.rows().await, expected.clone());
    }
    checks.finish();
}

/// MDBList reports a TVDB ID for the movie too, but TVDB numbers movies and series
/// separately: under `tvdb/169` the poster could be served for another title.
#[tokio::test]
async fn movie_poster_is_not_cached_under_the_tvdb_id_from_mdblist() {
    let mut checks = Checks::default();
    let expected: BTreeSet<String> = MOVIE.iter().map(|id| key(id, &DEFAULT)).collect();
    for external_cache_only in [false, true] {
        let case = format!("external cache only: {external_cache_only}");
        let s = Server::start(MOVIE[0], external_cache_only).await;
        checks.eq(&case, colour(&s.poster(MOVIE[0], &DEFAULT).await).as_str(), "default");
        let files = if external_cache_only { BTreeSet::new() } else { expected.clone() };
        checks.eq(&format!("{case}: files"), s.files("poster"), files);
        checks.eq(&format!("{case}: rows"), s.rows().await, expected.clone());
    }
    checks.finish();
}

#[tokio::test]
async fn variant_poster_is_shared_with_other_ids_as_that_variant() {
    let mut checks = Checks::default();
    for variant in &VARIANTS {
        for id in SERIES {
            let case = format!("{} via {id}", variant.colour);
            let s = Server::start(id, false).await;
            let rendered = s.poster(id, variant).await;
            checks.eq(&case, colour(&rendered).as_str(), variant.colour);
            checks.eq(&format!("{case}: files"), s.files("poster"), keys(SERIES, variant));
            checks.eq(&format!("{case}: rows"), s.rows().await, keys(SERIES, variant));

            for other in others(id) {
                let got = colour(&s.poster(other, &DEFAULT).await);
                checks.eq(&format!("{case}: default poster of {other}"), got.as_str(), "default");
            }
            for other in others(id) {
                // Without base images, any render would have to download one.
                let _ = std::fs::remove_dir_all(s.dir.path().join("base"));
                let before = s.downloads.load(Ordering::SeqCst);
                let got = s.poster(other, variant).await;
                let downloads = s.downloads.load(Ordering::SeqCst) - before;
                checks.eq(&format!("{case}: same variant of {other}"), got == rendered, true);
                checks.eq(&format!("{case}: downloads for the same variant of {other}"), downloads, 0);
            }
        }
    }
    checks.finish();
}

#[tokio::test]
async fn variant_poster_leaves_cached_defaults_of_other_ids_alone() {
    let mut checks = Checks::default();
    for variant in &VARIANTS {
        for id in SERIES {
            let case = format!("{} via {id}", variant.colour);
            let s = Server::start(id, false).await;
            s.poster(id, &DEFAULT).await;
            let default_file = |other| std::fs::read(s.path("poster", &key(other, &DEFAULT))).unwrap();
            let before = SERIES.map(default_file);
            s.poster(id, variant).await;
            checks.eq(&format!("{case}: default files unchanged"), SERIES.map(default_file) == before, true);
            for other in others(id) {
                let got = colour(&s.poster(other, &DEFAULT).await);
                checks.eq(&format!("{case}: default poster of {other}"), got.as_str(), "default");
            }
        }
    }
    checks.finish();
}

/// Refresh a stale variant and check that exactly the variant's files are
/// rewritten. With `ratings_known`, its key is found from the stored ratings
/// (fast path); otherwise only after looking the title up (slow path), as when
/// the stored ratings have expired.
async fn check_background_refresh(ratings_known: bool) {
    let mut checks = Checks::default();
    for variant in &VARIANTS {
        for id in SERIES {
            let case = format!("{} via {id}", variant.colour);
            let s = Server::start(id, false).await;
            s.poster(id, &DEFAULT).await;
            s.poster(id, variant).await;
            // Known good defaults and no variant files, whatever the above did.
            for other in others(id) {
                std::fs::write(s.path("poster", &key(other, &DEFAULT)), jpeg("default")).unwrap();
                let _ = std::fs::remove_file(s.path("poster", &key(other, variant)));
            }
            s.delete_rows().await;
            s.make_stale("poster", &key(id, variant));
            if !ratings_known {
                db::delete_all_available_ratings(&s.state.db).await.unwrap();
                s.state.available_ratings_cache.invalidate_all();
            }

            let served = colour(&s.poster(id, variant).await);
            checks.eq(&format!("{case}: served while refreshing"), served.as_str(), "old");
            checks.eq(&format!("{case}: rows written"), s.rows().await, keys(SERIES, variant));
            for each in SERIES {
                for v in [&DEFAULT, variant] {
                    let file = std::fs::read(s.path("poster", &key(each, v)));
                    let got = file.map_or("missing".into(), |b| colour(&b));
                    checks.eq(&format!("{case}: {} file of {each}", v.colour), got.as_str(), v.colour);
                }
            }
        }
    }
    checks.finish();
}

#[tokio::test]
async fn background_refresh_from_fast_path_writes_only_the_variant() {
    check_background_refresh(true).await;
}

#[tokio::test]
async fn background_refresh_from_slow_path_writes_only_the_variant() {
    check_background_refresh(false).await;
}

/// Without a disk cache only the `image_meta` rows are written for other IDs.
#[tokio::test]
async fn external_cache_only_records_the_variant_for_other_ids() {
    let mut checks = Checks::default();
    for variant in &VARIANTS {
        for id in SERIES {
            let case = format!("{} via {id}", variant.colour);
            let s = Server::start(id, true).await;
            checks.eq(&case, colour(&s.poster(id, variant).await).as_str(), variant.colour);
            checks.eq(&format!("{case}: rows"), s.rows().await, keys(SERIES, variant));
            let in_memory: Vec<String> = s.state.image_mem_cache.iter().map(|(k, _)| k.to_string()).collect();
            checks.eq(&format!("{case}: in memory"), in_memory, vec![key(id, variant)]);
            for other in others(id) {
                for v in [&DEFAULT, variant] {
                    let got = colour(&s.poster(other, v).await);
                    checks.eq(&format!("{case}: {} poster of {other}", v.colour), got.as_str(), v.colour);
                }
            }
            checks.eq(&format!("{case}: files"), s.files("poster"), BTreeSet::new());
        }
    }
    checks.finish();
}

/// The other image types and fanart.tv posters: the key differs only in the ID,
/// both when first rendered and when refreshed in the background.
#[tokio::test]
async fn other_images_are_shared_under_the_same_key_with_the_id_swapped() {
    let cases = [
        ("poster", "image_source=f&lang=de", "_f_de"),
        ("poster", "image_source=f&textless=true", "_f_tl"),
        // No fanart in these languages.
        ("poster", "image_source=f", "_f_fallback"),
        ("poster", "image_source=f&lang=fr", "_f_fallback_t_fr"),
        ("logo", "lang=de", "_l_t_de"),
        ("logo", "image_source=f", "_l_f_en"),
        ("backdrop", "", "_b_t"),
        ("episode", "", ""),
    ];
    let mut checks = Checks::default();
    for i in 0..3 {
        let s = Server::start(SERIES[i], false).await;
        for (kind, query, token) in cases {
            let ids = if kind == "episode" { EPISODE } else { SERIES };
            let case = format!("{kind} {query:?} via {}", ids[i]);
            let _ = std::fs::remove_dir_all(s.dir.path().join(format!("{kind}s")));
            s.delete_rows().await;

            s.get(kind, ids[i], query).await;
            let files = s.files(kind);
            let own = files.iter().find(|k| k.starts_with(ids[i])).unwrap_or_else(|| panic!("{case}: not cached")).clone();
            let tail = &own[ids[i].len()..];
            checks.eq(&format!("{case}: {tail} has the variant"), tail.starts_with(&format!("{token}@")), true);
            let expected: BTreeSet<String> = ids.iter().map(|id| format!("{id}{tail}")).collect();
            checks.eq(&format!("{case}: files"), files, expected.clone());
            checks.eq(&format!("{case}: rows"), s.rows().await, expected.clone());

            for k in expected.iter().filter(|k| **k != own) {
                let _ = std::fs::remove_file(s.path(kind, k));
            }
            s.delete_rows().await;
            s.make_stale(kind, &own);
            s.get(kind, ids[i], query).await;
            checks.eq(&format!("{case}: files after a refresh"), s.files(kind), expected.clone());
            checks.eq(&format!("{case}: rows after a refresh"), s.rows().await, expected);
        }
    }
    checks.finish();
}

// --- when images are refreshed ---

/// The date `days` days ago.
fn days_ago(days: i64) -> String {
    (chrono::Utc::now() - chrono::Duration::days(days)).format("%Y-%m-%d").to_string()
}

/// Cache a poster, make it `age` seconds old and request it twice. The first
/// request always gets the old file; whether it is refreshed depends on its age.
async fn check_refresh(checks: &mut Checks, case: &str, release_date: &str, age: u64, refreshed: bool) {
    let id = SERIES[0];
    let key = key(id, &DEFAULT);
    for in_memory in [false, true] {
        let case = format!("{case}, {}", if in_memory { "in memory" } else { "on disk" });
        let s = Server::start_released(release_date, id, false).await;
        s.poster(id, &DEFAULT).await;
        s.make_old("poster", &key, age);
        if in_memory {
            // Files behind a memory hit are only looked at once a minute.
            let mut entry = MemCacheEntry::new(jpeg("old").into(), None);
            entry.last_checked = Instant::now().checked_sub(Duration::from_secs(120)).unwrap();
            s.state.image_mem_cache.insert(key.clone(), entry).await;
        }

        let want = if refreshed { "default" } else { "old" };
        checks.eq(&format!("{case}: first response"), colour(&s.poster(id, &DEFAULT).await).as_str(), "old");
        checks.eq(&format!("{case}: file"), colour(&std::fs::read(s.path("poster", &key)).unwrap()).as_str(), want);
        checks.eq(&format!("{case}: next response"), colour(&s.poster(id, &DEFAULT).await).as_str(), want);
    }
}

/// An image made after the release is always younger than the title, so the
/// title's age alone must not be the limit.
#[tokio::test]
async fn image_made_after_release_is_refreshed() {
    let mut checks = Checks::default();
    check_refresh(&mut checks, "made 80 days after release", &days_ago(200), 120 * DAY, true).await;
    checks.finish();
}

#[tokio::test]
async fn new_images_and_images_of_old_titles_are_not_refreshed() {
    let mut checks = Checks::default();
    check_refresh(&mut checks, "recent title, new file", &days_ago(200), HOUR, false).await;
    check_refresh(&mut checks, "old title, old file", &days_ago(400), 300 * DAY, false).await;
    checks.finish();
}

#[tokio::test]
async fn images_without_a_past_release_date_are_refreshed_after_a_day() {
    let mut checks = Checks::default();
    for (name, date) in [("unreleased", UNRELEASED), ("unknown date", "")] {
        check_refresh(&mut checks, &format!("{name}, two days old"), date, 2 * DAY, true).await;
        check_refresh(&mut checks, &format!("{name}, an hour old"), date, HOUR, false).await;
    }
    checks.finish();
}

/// The stored rating sources go out of date like the images do.
#[tokio::test]
async fn stored_ratings_expire_for_recent_titles_only() {
    let mut checks = Checks::default();
    let id = SERIES[0];
    for (released, age, usable) in [(200, 120 * DAY, false), (200, HOUR, true), (400, 300 * DAY, true)] {
        let s = Server::start_released(&days_ago(released), id, false).await;
        s.poster(id, &DEFAULT).await;
        let updated = available_ratings::Entity::update_many()
            .col_expr(available_ratings::Column::UpdatedAt, Expr::value(chrono::Utc::now().timestamp() - age as i64))
            .filter(available_ratings::Column::IdKey.eq(id))
            .exec(&s.state.db)
            .await
            .unwrap();
        assert_eq!(updated.rows_affected, 1);
        let config = &s.state.config;
        let row = cache::read_available_ratings(&s.state.db, id, config.ratings_min_stale_secs, config.ratings_max_age_secs).await;
        checks.eq(&format!("released {released} days ago, row {} hours old: usable", age / HOUR), row.is_some(), usable);
    }
    checks.finish();
}
