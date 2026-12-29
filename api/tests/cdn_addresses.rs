//! The `/c/` address of an image is recorded when it is served, so that addresses
//! outlive a restart and the admin pages can show images that only the CDN has.
//! Recording must stay cheap: nothing is read or written for an image in memory.
//!
//! IDs are resolved in advance, and TMDB's API and images are a local mock.

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use axum::body::Body;
use axum::extract::Path;
use axum::http::{header, HeaderMap, Request, StatusCode};
use axum::routing::get;
use axum::{Json, Router};
use openposterdb_api::cache::{self, ImageType, MemCacheEntry};
use openposterdb_api::id::{EpisodeInfo, MediaType, ResolvedId};
use openposterdb_api::image::{cdn, serve};
use openposterdb_api::services::db::{self, RenderSettings};
use openposterdb_api::services::ratings::{RatingBadge, RatingSource, RatingsResult};
use openposterdb_api::services::tmdb::TmdbClient;
use openposterdb_api::{build_app, AppState, MIGRATIONS, SCHEMA_SQL};
use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend, Statement};
use serde_json::{json, Value};
use tower::ServiceExt;

const MOVIE: &str = "tt7777777";
const MOVIE_TMDB: u64 = 777_777;
const EPISODE: &str = "tt8888888";
/// As set up in `common`.
const CROSS_ID_PERMITS: usize = 8;
/// In the order in which badges come from the providers.
const FIVE_SOURCES: [RatingSource; 5] =
    [RatingSource::Imdb, RatingSource::Tmdb, RatingSource::Rt, RatingSource::Letterboxd, RatingSource::Mal];
const KINDS: [ImageType; 4] = [ImageType::Poster, ImageType::Logo, ImageType::Backdrop, ImageType::Episode];

fn picture(format: image::ImageFormat, w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbImage::from_pixel(w, h, image::Rgb([200, 30, 30]));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img).write_to(&mut out, format).unwrap();
    out.into_inner()
}

/// Has a poster, logo and backdrop for everything, the first two also in German.
async fn mock_tmdb(downloads: Arc<AtomicUsize>) -> String {
    let art = |path: &str, lang: Value| json!({"file_path": path, "iso_639_1": lang, "vote_average": 5.0});
    let images = json!({
        "posters": [art("/de.jpg", "de".into()), art("/textless.jpg", Value::Null)],
        "logos": [art("/logo.png", "en".into()), art("/logo-de.png", "de".into())],
        "backdrops": [art("/backdrop.jpg", Value::Null)],
    });
    let app = Router::new().route("/movie/{id}/images", get(|| async move { Json(images) })).route(
        "/t/p/{size}/{file}",
        get(move |Path((_, file)): Path<(String, String)>| async move {
            downloads.fetch_add(1, Ordering::SeqCst);
            if file.ends_with(".png") {
                picture(image::ImageFormat::Png, 200, 80)
            } else {
                picture(image::ImageFormat::Jpeg, 300, 200)
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(axum::serve(listener, app).into_future());
    format!("http://{addr}")
}

/// No ratings, so no provider lookups.
fn settings() -> RenderSettings {
    RenderSettings {
        ratings_limit: 0,
        logo_ratings_limit: 0,
        backdrop_ratings_limit: 0,
        episode_ratings_limit: 0,
        ..RenderSettings::default()
    }
}

struct Setup {
    app: Router,
    state: Arc<AppState>,
    token: String,
    /// Images downloaded from TMDB so far.
    downloads: Arc<AtomicUsize>,
    _dir: tempfile::TempDir,
}

async fn setup() -> Setup {
    setup_with(true, true).await
}

async fn setup_with(external_cache_only: bool, enable_cdn_redirects: bool) -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let (_, state) = common::setup_test_app_with_options(common::TestAppOptions {
        cache_dir_override: Some(dir.path().to_string_lossy().into_owned()),
        external_cache_only,
        enable_cdn_redirects,
        free_key_enabled: Some(true),
        disable_fanart: true,
        ..Default::default()
    })
    .await;
    let downloads = Arc::new(AtomicUsize::new(0));
    let base = mock_tmdb(downloads.clone()).await;
    let mut st = (*state).clone();
    st.tmdb = TmdbClient::new("test".into(), reqwest::Client::builder().no_proxy().build().unwrap())
        .with_api_base(&base)
        .with_image_base(&format!("{base}/t/p"));
    let state = Arc::new(st);
    resolve_ids(&state).await;
    state.global_settings_cache.insert((), Arc::new(settings())).await;
    let app = build_app(state.clone());
    let token = common::setup_admin(&app).await;
    Setup { app, state, token, downloads, _dir: dir }
}

async fn resolve_ids(state: &AppState) {
    let movie = ResolvedId {
        imdb_id: Some(MOVIE.into()),
        tmdb_id: MOVIE_TMDB,
        tvdb_id: None,
        media_type: MediaType::Movie,
        poster_path: Some("/poster.jpg".into()),
        release_date: Some("2000-01-01".into()),
        episode: None,
    };
    let episode = ResolvedId {
        imdb_id: Some(EPISODE.into()),
        media_type: MediaType::Episode,
        poster_path: Some("/still.jpg".into()),
        episode: Some(EpisodeInfo {
            show_tmdb_id: 1,
            season_number: 1,
            episode_number: 1,
            still_path: Some("/still.jpg".into()),
        }),
        ..movie.clone()
    };
    state.id_cache.insert(format!("imdb/{MOVIE}"), movie).await;
    state.id_cache.insert(format!("imdb/{EPISODE}"), episode).await;
}

/// What a restart does: the database stays, memory is empty.
async fn restart(s: &Setup) -> Setup {
    let mut st = (*s.state).clone();
    st.settings_hash_registry = moka::future::Cache::new(100);
    st.cdn_settings_ids = moka::future::Cache::new(100);
    st.image_mem_cache = moka::future::Cache::builder().max_capacity(100).support_invalidation_closures().build();
    st.available_ratings_cache = moka::future::Cache::new(100);
    let state = Arc::new(st);
    Setup { app: build_app(state.clone()), state, token: s.token.clone(), downloads: s.downloads.clone(), _dir: tempfile::tempdir().unwrap() }
}

type Answer = (StatusCode, HeaderMap, bytes::Bytes);

impl Setup {
    async fn send(&self, method: &str, uri: &str, token: Option<&str>) -> Answer {
        let mut req = Request::builder().method(method).uri(uri);
        if let Some(token) = token {
            req = req.header("authorization", format!("Bearer {token}"));
        }
        let res = self.app.clone().oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
        let (parts, body) = res.into_parts();
        let body = axum::body::to_bytes(body, usize::MAX).await.unwrap();
        self.settle().await;
        (parts.status, parts.headers, body)
    }

    async fn get(&self, uri: &str) -> Answer {
        self.send("GET", uri, None).await
    }

    async fn admin(&self, method: &str, uri: &str) -> Answer {
        self.send(method, uri, Some(&self.token)).await
    }

    /// Wait for addresses to be recorded and copies for other ID types to be written.
    /// Lock and permit are taken before the response.
    async fn settle(&self) {
        for _ in 0..1000 {
            let recording = self.state.refresh_locks.iter().any(|(key, _)| key.starts_with("cdn/"));
            if !recording && self.state.cross_id_semaphore.available_permits() == CROSS_ID_PERMITS {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        panic!("background work did not finish in time");
    }

    /// Request an image as a user does and return where that redirects to.
    async fn redirect(&self, uri: &str) -> String {
        let (status, headers, _) = self.get(&format!("/t0-free-rpdb{uri}")).await;
        assert_eq!(status, StatusCode::FOUND, "{uri}");
        headers[header::LOCATION].to_str().unwrap().to_string()
    }

    /// Follow the redirect too. Returns the address.
    async fn view(&self, uri: &str) -> String {
        let location = self.redirect(uri).await;
        let (status, _, body) = self.get(&location).await;
        assert_eq!(status, StatusCode::OK, "{location}: {body:?}");
        location
    }

    /// Give the movie ratings from these sources.
    async fn rate(&self, sources: &[RatingSource]) {
        let badges = sources.iter().map(|&source| RatingBadge { source, value: "80".into() }).collect();
        let result = RatingsResult { badges, ..Default::default() };
        self.state.ratings_cache.insert(format!("{MOVIE_TMDB}/movie"), result).await;
    }

    async fn sql(&self, sql: &str) {
        self.state.db.execute_unprepared(sql).await.unwrap();
    }

    /// Every row that holds anything about images.
    async fn rows(&self) -> Vec<String> {
        let sql = "SELECT cache_key || '|' || image_type || '|' || created_at || '|' || updated_at || '|' || ifnull(cdn_settings_id, '-') AS r FROM image_meta \
                   UNION ALL SELECT id || '|' || hash || '|' || tail || '|' || settings || '|' || last_used_at FROM cdn_settings \
                   UNION ALL SELECT id_key || '|' || sources || '|' || updated_at FROM available_ratings ORDER BY 1";
        strings(&self.state.db, sql).await
    }

    /// The hash and tail of each stored row.
    async fn stored(&self) -> Vec<String> {
        strings(&self.state.db, "SELECT hash || tail AS r FROM cdn_settings ORDER BY id").await
    }

    /// Cache keys of a kind as recorded, without those copied to other ID types.
    async fn key(&self, kind: ImageType) -> String {
        let sql = format!("SELECT cache_key AS r FROM image_meta WHERE image_type = '{}' AND cache_key LIKE 'imdb/%'", kind.db_value());
        let mut keys = strings(&self.state.db, &sql).await;
        assert_eq!(keys.len(), 1, "{keys:?}");
        keys.remove(0)
    }

    /// The JSON 404 of the preview once an image has left memory.
    async fn missing(&self, kind: ImageType, key: &str) -> Value {
        self.state.image_mem_cache.invalidate(key).await;
        let (status, _, body) = self.admin("GET", &image_uri(kind, key)).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["external_cache_only"], true);
        assert!(body["error"].as_str().unwrap().contains(key));
        body
    }
}

async fn strings(db: &DatabaseConnection, sql: &str) -> Vec<String> {
    let rows = db.query_all(Statement::from_string(DbBackend::Sqlite, sql)).await.unwrap();
    rows.iter().map(|r| r.try_get("", "r").unwrap()).collect()
}

fn image_uri(kind: ImageType, key: &str) -> String {
    let end = if matches!(kind, ImageType::Poster | ImageType::Episode) { "/image" } else { "" };
    format!("/api/admin/{}/{key}{end}", kind.subdir())
}

fn render_uri(kind: ImageType, key: &str) -> String {
    format!("/api/admin/{}/{key}/render", kind.subdir())
}

fn title(kind: ImageType) -> &'static str {
    if kind == ImageType::Episode { EPISODE } else { MOVIE }
}

fn uri(kind: ImageType, end: &str) -> String {
    format!("/imdb/{}-default/{}{end}", kind.label(), title(kind))
}

const POSTER: &str = "/imdb/poster-default/tt7777777.jpg";

// --- recording ---

#[tokio::test]
async fn recorded_address_equals_the_redirect_byte_for_byte() {
    for kind in KINDS {
        let ext = kind.ext();
        let mut ends = vec![
            String::new(),
            format!(".{ext}"),
            "?imageSize=medium".into(),
            format!(".{ext}?imageSize=medium"),
        ];
        if kind == ImageType::Logo {
            // Redirects spell this `very-large`.
            ends.push(format!(".{ext}?imageSize=verylarge"));
        }
        if kind == ImageType::Episode {
            ends.push("?imageSize=small".into());
        }
        for end in ends {
            let s = setup().await;
            let location = s.view(&uri(kind, &end)).await;
            assert!(location.starts_with("/c/") && location.contains(title(kind)));
            let key = s.key(kind).await;
            assert_eq!(s.missing(kind, &key).await["cdn_url"], *location, "{kind:?} {end}");
        }
    }
}

#[tokio::test]
async fn addresses_outlive_the_registry_and_a_restart() {
    let s = setup().await;
    let location = s.view(POSTER).await;
    s.state.settings_hash_registry.invalidate_all();
    assert_eq!(s.get(&location).await.0, StatusCode::OK);

    let s = restart(&s).await;
    let before = s.rows().await;
    assert_eq!(s.get(&location).await.0, StatusCode::OK);
    // The row already refers to these settings.
    assert_eq!(s.stored().await.len(), 1);
    assert_eq!(before.len(), s.rows().await.len());

    // Read once, then from memory.
    s.state.db.clone().close().await.unwrap();
    assert_eq!(s.get(&location).await.0, StatusCode::OK);
    s.state.settings_hash_registry.invalidate_all();
    let (status, headers, _) = s.get(&location).await;
    assert_eq!((status, &headers[header::CACHE_CONTROL]), (StatusCode::SERVICE_UNAVAILABLE, &"no-store".parse().unwrap()));
}

#[tokio::test]
async fn redirects_and_errors_write_nothing() {
    let s = setup().await;
    let before = s.rows().await;
    s.redirect(POSTER).await;
    // A movie has no episode still.
    let location = s.redirect(&format!("/imdb/episode-default/{MOVIE}.jpg")).await;
    let (status, headers, _) = s.get(&location).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(headers[header::CACHE_CONTROL], "public, max-age=3600");
    assert_eq!(s.rows().await, before);
}

#[tokio::test]
async fn memory_hits_neither_write_nor_need_the_database() {
    let s = setup().await;
    let mut locations = Vec::new();
    for kind in KINDS {
        locations.push(s.view(&uri(kind, "")).await);
    }
    // Any further write would replace these.
    s.sql("UPDATE cdn_settings SET last_used_at = 1").await;
    s.sql("UPDATE image_meta SET cdn_settings_id = -cdn_settings_id").await;
    let before = s.rows().await;
    for location in &locations {
        assert_eq!(s.get(location).await.0, StatusCode::OK);
    }
    assert_eq!(s.rows().await, before);

    s.state.db.clone().close().await.unwrap();
    for location in &locations {
        assert_eq!(s.get(location).await.0, StatusCode::OK);
    }
}

#[tokio::test]
async fn a_second_hash_for_the_same_image_is_stored_too() {
    let s = setup().await;
    let first = s.view(&uri(ImageType::Backdrop, ".jpg")).await;
    // Backdrops have no text: the language is in the hash but not in the key.
    let second = s.view(&uri(ImageType::Backdrop, ".jpg?lang=de")).await;
    assert_ne!(first, second);
    assert_eq!(s.stored().await.len(), 2);
    // The image keeps the address it has.
    let key = s.key(ImageType::Backdrop).await;
    assert_eq!(s.missing(ImageType::Backdrop, &key).await["cdn_url"], *first);

    let s = restart(&s).await;
    for location in [first, second] {
        assert_eq!(s.get(&location).await.0, StatusCode::OK);
    }
}

/// An order that leaves sources out continues in another order than one that names
/// them all.
#[tokio::test]
async fn orders_with_different_badges_have_different_addresses() {
    let s = setup().await;
    s.rate(&FIVE_SOURCES).await;
    let mut seen = Vec::new();
    for order in ["", "mal,imdb,lb,rt,rta,mc,tmdb,trakt,mdblist,ebert"] {
        let location = s.redirect(&format!("{POSTER}?ratings_limit=3&ratings_order={order}")).await;
        let (status, _, body) = s.get(&location).await;
        assert_eq!(status, StatusCode::OK);
        seen.push((location, body));
    }
    assert_ne!(seen[0].0, seen[1].0);
    assert!(seen[0].1 != seen[1].1, "the images are the same");
}

/// An upgrade can change which address settings have. The row of an old address keeps
/// the old settings until a redirect leads there again.
#[tokio::test]
async fn an_address_from_before_an_upgrade_works_until_it_is_taken_over() {
    let s = setup().await;
    s.rate(&FIVE_SOURCES).await;
    let uri = format!("{POSTER}?ratings_limit=3");
    let location = s.redirect(&uri).await;
    let hash = location.split('/').nth(2).unwrap();
    // This order once had the address of the default one.
    let old = RenderSettings { ratings_order: "".into(), ratings_limit: 3, ..settings() };
    assert_ne!(serve::settings_hash(&old, ImageType::Poster, None), hash);
    db::upsert_cdn_settings(&s.state.db, hash, ".jpg", &old).await.unwrap();

    let s = restart(&s).await;
    let (status, _, old_image) = s.get(&location).await;
    assert_eq!(status, StatusCode::OK);
    let order = async |s: &Setup| db::find_cdn_settings_by_hash(&s.state.db, hash).await.unwrap().unwrap().ratings_order;
    assert_eq!(&*order(&s).await, "", "serving it doesn't change the row");

    assert_eq!(s.view(&uri).await, location);
    assert_eq!(*order(&s).await, db::default_ratings_order());
    assert_eq!(s.stored().await.len(), 1);

    let s = restart(&s).await;
    let (status, _, image) = s.get(&location).await;
    assert_eq!(status, StatusCode::OK);
    assert!(image != old_image, "still made with the old settings");
}

/// Settings in use must not age out while their images stay in memory.
#[tokio::test]
async fn last_use_is_noted_again_once_the_id_has_expired() {
    let s = setup().await;
    let location = s.view(POSTER).await;
    let key = s.key(ImageType::Poster).await;
    s.sql("UPDATE cdn_settings SET last_used_at = 1").await;
    s.sql("UPDATE image_meta SET cdn_settings_id = 12345").await;
    s.state.cdn_settings_ids.invalidate_all();
    let downloads = s.downloads.load(Ordering::SeqCst);
    assert_eq!(s.get(&location).await.0, StatusCode::OK);
    assert_eq!(s.downloads.load(Ordering::SeqCst), downloads, "served from memory");
    let used = "SELECT CAST(last_used_at AS TEXT) AS r FROM cdn_settings";
    assert_ne!(strings(&s.state.db, used).await, ["1"]);
    // The image itself is not written again.
    let row = db::find_image_meta(&s.state.db, ImageType::Poster, &key).await.unwrap().unwrap();
    assert_eq!(row.cdn_settings_id, Some(12345));
}

/// The CDN has one image per address, so the preview must not take a newer one for
/// an older one of the same title.
#[tokio::test]
async fn an_address_belongs_to_the_newest_image() {
    let s = setup().await;
    let uri = format!("{POSTER}?ratings_limit=3");
    s.rate(&[RatingSource::Imdb]).await;
    let location = s.view(&uri).await;
    let old = s.key(ImageType::Poster).await;
    s.sql("UPDATE image_meta SET updated_at = 1").await;
    // Neither another title nor another kind takes the address away.
    for (key, kind) in [("tt77777770@i", 'p'), ("tt7777777_l_t_en@i", 'l')] {
        s.sql(&format!(
            "INSERT INTO image_meta (cache_key, image_type, created_at, updated_at, cdn_settings_id) \
             SELECT 'imdb/{key}', '{kind}', 9, 9, cdn_settings_id FROM image_meta WHERE cache_key = '{old}'"
        ))
        .await;
    }
    assert_eq!(s.missing(ImageType::Poster, &old).await["cdn_url"], *location);

    s.rate(&[RatingSource::Imdb, RatingSource::Tmdb]).await;
    assert_eq!(s.view(&uri).await, location);
    let new = old.replace("@i.", "@it.");
    assert_eq!(s.missing(ImageType::Poster, &new).await["cdn_url"], *location);
    let missing = s.missing(ImageType::Poster, &old).await;
    assert_eq!(missing["cdn_url"], Value::Null);
    assert!(missing["created_at"].is_i64());
}

/// Validation ignores spaces around the keys, so they could make the row any size.
#[tokio::test]
async fn stored_rating_lists_are_normalised() {
    let s = setup().await;
    let padded = RenderSettings {
        ratings_order: format!("tmdb{}, imdb", " ".repeat(5000)).into(),
        ratings_exclude: " rt ,mc ".into(),
        ..RenderSettings::default()
    };
    db::validate_ratings_order(&padded.ratings_order).unwrap();
    let hash = serve::settings_hash(&padded, ImageType::Poster, None);
    db::upsert_cdn_settings(&s.state.db, &hash, "", &padded).await.unwrap();
    let stored = db::find_cdn_settings_by_hash(&s.state.db, &hash).await.unwrap().unwrap();
    assert_eq!((&*stored.ratings_order, &*stored.ratings_exclude), ("tmdb,imdb", "rt,mc"));
    assert_eq!(serve::settings_hash(&stored, ImageType::Poster, None), hash);
}

#[tokio::test]
async fn hashes_put_together_with_another_kind_or_size_are_not_recorded() {
    let s = setup().await;
    let location = s.redirect(&uri(ImageType::Poster, "")).await;
    for wrong in [
        location.replace("poster-default", "backdrop-default"),
        location.replace("poster-default", "logo-default"),
        format!("{location}?imageSize=large"),
    ] {
        assert_eq!(s.get(&wrong).await.0, StatusCode::OK, "{wrong}");
    }
    assert!(s.stored().await.is_empty());
    let key = s.key(ImageType::Logo).await;
    assert_eq!(s.missing(ImageType::Logo, &key).await["cdn_url"], Value::Null);
}

#[tokio::test]
async fn unknown_hash_is_cached_only_briefly() {
    let s = setup().await;
    let location = s.redirect(POSTER).await;
    s.state.settings_hash_registry.invalidate_all();
    let (status, headers, _) = s.get(&location).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(headers[header::CACHE_CONTROL], "public, max-age=60");
    // It isn't remembered as unknown.
    s.view(POSTER).await;
}

#[tokio::test]
async fn hashes_that_cannot_be_ours_do_not_reach_the_database() {
    let s = setup().await;
    s.state.db.clone().close().await.unwrap();
    for hash in ["deadbeef", &"A".repeat(32), &"g".repeat(32), &"a".repeat(33)] {
        assert_eq!(s.get(&format!("/c/{hash}{POSTER}")).await.0, StatusCode::NOT_FOUND, "{hash}");
    }
    let (status, ..) = s.get(&format!("/c/{}{POSTER}", "a".repeat(32))).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn stored_settings_from_other_versions() {
    let s = setup().await;
    let location = s.view(POSTER).await;
    let key = s.key(ImageType::Poster).await;

    // A field that was added since, and one that is gone.
    s.sql("UPDATE cdn_settings SET settings = json_set(json_remove(settings, '$.poster_fit'), '$.gone', 1)").await;
    let fresh = restart(&s).await;
    assert_eq!(fresh.missing(ImageType::Poster, &key).await["cdn_url"], *location);
    assert_eq!(fresh.get(&location).await.0, StatusCode::OK);

    // A value that no longer exists.
    s.sql("UPDATE cdn_settings SET settings = json_set(settings, '$.poster_position', 'nowhere')").await;
    let fresh = restart(&s).await;
    assert_eq!(fresh.missing(ImageType::Poster, &key).await["cdn_url"], Value::Null);
    assert_eq!(fresh.get(&location).await.0, StatusCode::NOT_FOUND);

    // A reference to a row that was removed.
    s.sql("DELETE FROM cdn_settings").await;
    assert_eq!(s.missing(ImageType::Poster, &key).await["cdn_url"], Value::Null);
}

#[tokio::test]
async fn purge_and_refetch_start_over() {
    let s = setup().await;
    let location = s.view(POSTER).await;
    let key = s.key(ImageType::Poster).await;
    s.sql("UPDATE image_meta SET created_at = 1").await;
    assert_eq!(s.missing(ImageType::Poster, &key).await["created_at"], 1);

    let (status, ..) = s.admin("DELETE", &format!("/api/admin/posters/imdb/{MOVIE}")).await;
    assert_eq!(status, StatusCode::OK);
    let gone = s.missing(ImageType::Poster, &key).await;
    assert_eq!((&gone["cdn_url"], &gone["created_at"]), (&Value::Null, &Value::Null));
    // Visitors still hold the address, so it keeps working.
    assert_eq!(s.stored().await.len(), 1);

    resolve_ids(&s.state).await;
    let (status, ..) = s.admin("POST", &format!("/api/admin/posters/imdb/{MOVIE}/fetch")).await;
    assert_eq!(status, StatusCode::OK);
    let again = s.missing(ImageType::Poster, &key).await;
    assert_eq!(again["cdn_url"], Value::Null);
    assert!(again["created_at"].as_i64().unwrap() > 1);

    assert_eq!(s.view(POSTER).await, location);
    assert_eq!(s.missing(ImageType::Poster, &key).await["cdn_url"], *location);
}

/// A server with files records addresses as well, and what it reads from disk
/// already tells whether that has been done.
#[tokio::test]
async fn with_files_an_address_is_recorded_once() {
    let s = setup_with(false, true).await;
    s.view(POSTER).await;
    let key = s.key(ImageType::Poster).await;
    s.state.image_mem_cache.invalidate(&key).await;
    s.sql("UPDATE image_meta SET cdn_settings_id = 12345").await;
    let before = s.rows().await;
    s.view(POSTER).await;
    assert!(s.state.image_mem_cache.contains_key(&key));
    assert_eq!(s.rows().await, before);
}

/// Fanart-preferred posters are rendered on a path of their own.
#[tokio::test]
async fn fanart_posters_are_recorded() {
    let s = setup().await;
    let mut st = (*s.state).clone();
    st.fanart = Some(openposterdb_api::services::fanart::FanartClient::new("test".into(), reqwest::Client::new()));
    let none = openposterdb_api::services::fanart::FanartImages { posters: vec![], logos: vec![], backdrops: vec![] };
    st.fanart_cache.insert(format!("movie:{MOVIE_TMDB}"), Arc::new(none)).await;
    let state = Arc::new(st);
    let s = Setup { app: build_app(state.clone()), state, ..s };
    let location = s.view(&format!("{POSTER}?image_source=f")).await;
    let key = s.key(ImageType::Poster).await;
    assert!(key.contains("_f_fallback"), "{key}");
    assert_eq!(s.missing(ImageType::Poster, &key).await["cdn_url"], *location);

    let (status, headers, _) = s.admin("POST", &render_uri(ImageType::Poster, &key)).await;
    assert_eq!((status, &headers["x-image-match"]), (StatusCode::OK, &"exact".parse().unwrap()));
}

// --- cleanup ---

const NOW: i64 = 1_800_000_000;
const DAY: i64 = 86_400;

async fn add_settings(db: &DatabaseConnection, id: i64, last_used_at: i64) {
    let sql = format!("INSERT INTO cdn_settings (id, hash, tail, settings, last_used_at) VALUES ({id}, '{id}', '', '{{}}', {last_used_at})");
    db.execute_unprepared(&sql).await.unwrap();
}

async fn ids(db: &DatabaseConnection) -> Vec<String> {
    strings(db, "SELECT CAST(id AS TEXT) AS r FROM cdn_settings ORDER BY id").await
}

#[tokio::test]
async fn cleanup_removes_old_settings_unless_an_image_has_them() {
    let s = setup().await;
    let db = &s.state.db;
    add_settings(db, 1, NOW - 91 * DAY).await;
    add_settings(db, 2, NOW - 91 * DAY).await;
    add_settings(db, 3, NOW - 89 * DAY).await;
    for (key, id) in [("imdb/tt1@", Some(2)), ("imdb/tt2@", Some(2)), ("imdb/tt3@", None)] {
        cache::upsert_meta_db(db, key, None, ImageType::Poster).await.unwrap();
        if let Some(id) = id {
            db::set_image_cdn_settings(db, key, ImageType::Poster, id).await.unwrap();
        }
    }
    assert_eq!(db::delete_unused_cdn_settings(db, NOW).await.unwrap(), 1);
    assert_eq!(ids(db).await, ["2", "3"]);

    // The id of a deleted row is never given to another.
    db::delete_all_image_meta(db, i64::MAX).await.unwrap();
    assert_eq!(db::delete_unused_cdn_settings(db, NOW + 2 * DAY).await.unwrap(), 2);
    let id = db::upsert_cdn_settings(db, "a", "", &settings()).await.unwrap();
    assert!(id > 3, "{id}");
}

#[tokio::test]
async fn cleanup_keeps_a_limited_number_of_unreferenced_settings() {
    let s = setup().await;
    let db = &s.state.db;
    let kept = db::MAX_UNREFERENCED_CDN_SETTINGS as i64;
    // The higher the id, the longer ago it was used.
    let insert = format!(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {}) \
         INSERT INTO cdn_settings (id, hash, tail, settings, last_used_at) SELECT i, i, '', '{{}}', unixepoch() - i FROM n",
        kept + 1500
    );
    db.execute_unprepared(&insert).await.unwrap();
    cache::upsert_meta_db(db, "imdb/tt1@", None, ImageType::Poster).await.unwrap();
    db::set_image_cdn_settings(db, "imdb/tt1@", ImageType::Poster, kept + 1500).await.unwrap();

    let mut cleanup = db::CdnSettingsCleanup::default();
    assert_eq!(cleanup.run_if_due(db).await.unwrap(), 1499);
    let left = ids(db).await;
    assert_eq!(left.len() as i64, kept + 1);
    assert_eq!(left[left.len() - 2..], [kept.to_string(), (kept + 1500).to_string()]);

    // Not again until a day later, or after as many new ones.
    add_settings(db, 100_000, 1).await;
    assert_eq!(cleanup.run_if_due(db).await.unwrap(), 0);
    assert!(ids(db).await.contains(&"100000".to_string()));
    db.execute_unprepared(&insert.replace("SELECT i, i,", "SELECT i + 200000, i + 200000,")).await.unwrap();
    assert!(cleanup.run_if_due(db).await.unwrap() > 0);
    assert_eq!(ids(db).await.len() as i64, kept + 1);
}

/// It deletes in several steps, so ids that were remembered may be gone even then.
#[tokio::test]
async fn failed_cleanup_forgets_the_ids_too() {
    let s = setup().await;
    add_settings(&s.state.db, 1, 1).await;
    s.sql("CREATE TRIGGER fail BEFORE DELETE ON cdn_settings BEGIN SELECT RAISE(ABORT, 'no'); END").await;
    s.state.cdn_settings_ids.insert("1".into(), 1).await;
    cdn::clean_up_settings(&s.state, &mut Default::default()).await;
    assert_eq!(ids(&s.state.db).await, ["1"]);
    assert!(!s.state.cdn_settings_ids.contains_key("1"));
}

// --- admin ---

#[tokio::test]
async fn admin_serves_memory_and_lists_what_is_in_it() {
    let s = setup().await;
    for kind in KINDS {
        s.view(&uri(kind, "")).await;
        let key = s.key(kind).await;
        for (query, status) in [("", StatusCode::OK), ("?thumb=true", StatusCode::OK)] {
            let (got, headers, body) = s.admin("GET", &format!("{}{query}", image_uri(kind, &key))).await;
            assert_eq!(got, status, "{kind:?}{query}");
            assert_eq!(headers[header::CONTENT_TYPE], kind.content_type());
            assert_eq!(headers[header::CACHE_CONTROL], "private, no-cache");
            assert!(image::load_from_memory(&body).is_ok());
        }
        let list = format!("/api/admin/{}", kind.subdir());
        let in_memory = |body: bytes::Bytes| {
            let json: Value = serde_json::from_slice(&body).unwrap();
            let items = json["items"].as_array().unwrap().clone();
            items.iter().find(|i| i["cache_key"] == key.as_str()).unwrap()["in_memory"].clone()
        };
        assert_eq!(in_memory(s.admin("GET", &list).await.2), true);
        s.state.image_mem_cache.invalidate(&key).await;
        assert_eq!(in_memory(s.admin("GET", &list).await.2), false);

        // A thumbnail gets nothing but the 404.
        let (status, _, body) = s.admin("GET", &format!("{}?thumb=true", image_uri(kind, &key))).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body.as_object().unwrap().keys().collect::<Vec<_>>(), ["error"]);
    }
}

#[tokio::test]
async fn without_redirects_there_is_no_address() {
    let s = setup().await;
    s.view(POSTER).await;
    let key = s.key(ImageType::Poster).await;
    let mut st = (*s.state).clone();
    st.config.enable_cdn_redirects = false;
    let state = Arc::new(st);
    let s = Setup { app: build_app(state.clone()), state, ..s };
    let body = s.missing(ImageType::Poster, &key).await;
    assert_eq!(body["cdn_url"], Value::Null);
    assert!(body["created_at"].is_i64());
    // A row of another kind doesn't count.
    assert_eq!(s.missing(ImageType::Logo, &key).await["created_at"], Value::Null);
}

#[tokio::test]
async fn render_makes_the_same_image_and_stores_nothing() {
    let s = setup().await;
    for (kind, query) in [
        (ImageType::Poster, ""),
        (ImageType::Poster, "?lang=de&imageSize=large"),
        (ImageType::Poster, "?textless=true&badge_shape=p&fit=blur"),
        (ImageType::Logo, "?lang=de"),
        (ImageType::Backdrop, "?position=bl&edge_inset_x=5&imageSize=small"),
        (ImageType::Episode, "?blur=true&imageSize=small"),
    ] {
        s.sql("DELETE FROM image_meta").await;
        s.state.image_mem_cache.invalidate_all();
        let location = s.view(&uri(kind, query)).await;
        let original = s.get(&location).await.2;
        let key = s.key(kind).await;
        s.missing(kind, &key).await;
        s.state.image_inflight.invalidate(&key).await;
        s.sql("UPDATE image_meta SET created_at = 1, updated_at = 1").await;
        let before = s.rows().await;

        let (status, headers, body) = s.admin("POST", &render_uri(kind, &key)).await;
        assert_eq!(status, StatusCode::OK, "{key}: {body:?}");
        assert_eq!(headers["x-image-match"], "exact", "{key}");
        assert_eq!(headers[header::CACHE_CONTROL], "private, no-store");
        assert_eq!(headers[header::CONTENT_TYPE], kind.content_type());
        assert_eq!(body, original, "{key}");
        assert_eq!(s.rows().await, before);
        assert!(!s.state.image_inflight.contains_key(&key));
        assert_eq!(s.admin("GET", &image_uri(kind, &key)).await.2, original, "kept in memory");
    }
}

#[tokio::test]
async fn render_tells_when_the_ratings_have_changed() {
    let s = setup().await;
    let rate = |sources| s.rate(sources);
    rate(&[RatingSource::Imdb, RatingSource::Tmdb]).await;
    s.view(&format!("{POSTER}?ratings_limit=3")).await;
    let key = s.key(ImageType::Poster).await;
    assert!(key.contains("@it."), "{key}");
    s.state.image_mem_cache.invalidate(&key).await;

    let matches = async || {
        let before = s.rows().await;
        let (status, headers, _) = s.admin("POST", &render_uri(ImageType::Poster, &key)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(s.rows().await, before);
        headers["x-image-match"].to_str().unwrap().to_string()
    };
    rate(&[RatingSource::Imdb]).await;
    assert_eq!(matches().await, "changed");
    assert_eq!(s.state.image_mem_cache.iter().count(), 0, "only the same image is kept");
    // A new rating is not part of this image.
    rate(&[RatingSource::Rt, RatingSource::Imdb, RatingSource::Tmdb]).await;
    assert_eq!(matches().await, "exact");
}

#[tokio::test]
async fn purge_during_a_render_is_not_undone() {
    let s = setup().await;
    s.view(POSTER).await;
    let key = s.key(ImageType::Poster).await;
    s.state.image_mem_cache.invalidate(&key).await;

    // Hold the render up between the download and the drawing.
    let permits = s.state.render_semaphore.clone().acquire_many_owned(4).await.unwrap();
    let downloads = s.downloads.load(Ordering::SeqCst);
    let uri = render_uri(ImageType::Poster, &key);
    let purge = async {
        while s.downloads.load(Ordering::SeqCst) == downloads {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let (status, ..) = s.admin("DELETE", &format!("/api/admin/posters/{key}?scope=variant")).await;
        assert_eq!(status, StatusCode::OK);
        drop(permits);
    };
    let ((status, headers, _), ()) = tokio::join!(s.admin("POST", &uri), purge);
    assert_eq!((status, &headers["x-image-match"]), (StatusCode::OK, &"exact".parse().unwrap()));
    assert!(!s.state.image_mem_cache.contains_key(&key));
}

/// With fanart out of order, a request may get a logo in another language. So does
/// the preview, but the next request must get to try fanart again.
#[tokio::test]
async fn render_makes_a_logo_while_fanart_fails_but_does_not_keep_it() {
    let s = setup().await;
    let mut st = (*s.state).clone();
    let fanart = openposterdb_api::services::fanart::FanartClient::new("test".into(), reqwest::Client::builder().no_proxy().build().unwrap());
    st.fanart = Some(fanart.with_api_base("http://127.0.0.1:9"));
    let images = Arc::new(serde_json::from_value(json!({
        "logos": [{"file_path": "/logo-ja.png", "iso_639_1": "ja", "vote_average": 5.0}]
    })).unwrap());
    for lang in ["en", "*"] {
        st.tmdb_images_cache.insert(format!("movie:{MOVIE_TMDB}:{lang}"), Arc::clone(&images)).await;
    }
    let state = Arc::new(st);
    let s = Setup { app: build_app(state.clone()), state, ..s };
    s.view(&uri(ImageType::Logo, "")).await;
    let key = s.key(ImageType::Logo).await;

    // Once with the failure still remembered, once with fanart failing anew.
    for _ in 0..2 {
        s.state.image_mem_cache.invalidate(&key).await;
        let (status, headers, body) = s.admin("POST", &render_uri(ImageType::Logo, &key)).await;
        assert_eq!(status, StatusCode::OK, "{body:?}");
        assert_eq!(headers["x-image-match"], "exact");
        assert!(!s.state.image_mem_cache.contains_key(&key));
        s.state.fanart_failed.invalidate_all();
    }
}

#[tokio::test]
async fn render_refuses_what_it_cannot_make() {
    let s = setup().await;
    let poster = |key: &str| render_uri(ImageType::Poster, key);
    assert_eq!(s.admin("POST", &poster(&format!("imdb/{MOVIE}@.zm"))).await.0, StatusCode::NOT_FOUND, "no such image");

    let old = format!("imdb/{MOVIE}@i.zm");
    cache::upsert_meta_db(&s.state.db, &old, None, ImageType::Poster).await.unwrap();
    let (status, _, body) = s.admin("POST", &poster(&old)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(String::from_utf8_lossy(&body).contains("can't be made again"));
    assert_eq!(s.admin("POST", &render_uri(ImageType::Logo, &old)).await.0, StatusCode::NOT_FOUND, "another kind");
    assert_eq!(s.admin("POST", &poster("nope/tt1")).await.0, StatusCode::BAD_REQUEST);

    for kind in KINDS {
        assert_eq!(s.send("POST", &render_uri(kind, &old), None).await.0, StatusCode::UNAUTHORIZED);
    }
}

#[tokio::test]
async fn with_files_the_admin_endpoints_are_unchanged() {
    let s = setup_with(false, true).await;
    s.view(POSTER).await;
    let key = s.key(ImageType::Poster).await;
    let (_, _, body) = s.admin("GET", "/api/admin/posters").await;
    let list: Value = serde_json::from_slice(&body).unwrap();
    assert!(list["items"].as_array().unwrap().iter().all(|i| i.get("in_memory").is_none()));

    let (status, headers, _) = s.admin("GET", &image_uri(ImageType::Poster, &key)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(headers.get(header::CACHE_CONTROL).is_none());

    // Memory doesn't stand in for a file.
    let entry = MemCacheEntry::new("x".into(), None);
    s.state.image_mem_cache.insert("imdb/tt1@.zm".into(), entry).await;
    let (status, _, body) = s.admin("GET", &image_uri(ImageType::Poster, "imdb/tt1@.zm")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let body: Value = serde_json::from_slice(&body).unwrap();
    assert!(body.get("external_cache_only").is_none() && body.get("cdn_url").is_none());

    assert_eq!(s.admin("POST", &render_uri(ImageType::Poster, &key)).await.0, StatusCode::BAD_REQUEST);
}

// --- migration ---

#[tokio::test]
async fn an_old_database_gets_the_column_and_table() {
    let dir = tempfile::tempdir().unwrap();
    let opts = sqlx::sqlite::SqliteConnectOptions::new().filename(dir.path().join("old.db")).create_if_missing(true);
    let pool = sqlx::sqlite::SqlitePoolOptions::new().connect_with(opts).await.unwrap();
    let db = sea_orm::SqlxSqliteConnector::from_sqlx_sqlite_pool(pool);
    let is_new = |sql: &str| sql.contains("cdn_settings");
    for sql in SCHEMA_SQL.iter().filter(|sql| !is_new(sql)) {
        db.execute_unprepared(sql).await.unwrap();
    }
    for (sql, _) in MIGRATIONS.iter().filter(|(sql, _)| !is_new(sql)) {
        let _ = db.execute_unprepared(sql).await;
    }
    db.execute_unprepared("INSERT INTO image_meta (cache_key, image_type, created_at, updated_at) VALUES ('imdb/tt1@', 'p', 5, 6)")
        .await
        .unwrap();

    // Twice, as on every start.
    for _ in 0..2 {
        for sql in SCHEMA_SQL {
            db.execute_unprepared(sql).await.unwrap();
        }
        for (sql, expected) in MIGRATIONS {
            if let Err(e) = db.execute_unprepared(sql).await {
                assert!(e.to_string().to_lowercase().contains(expected), "{sql}: {e}");
            }
        }
    }
    let row = db::find_image_meta(&db, ImageType::Poster, "imdb/tt1@").await.unwrap().unwrap();
    assert_eq!((row.created_at, row.updated_at, row.cdn_settings_id), (5, 6, None));

    let hash = serve::settings_hash(&settings(), ImageType::Poster, None);
    let id = db::upsert_cdn_settings(&db, &hash, "", &settings()).await.unwrap();
    assert_eq!(db::upsert_cdn_settings(&db, &hash, "", &settings()).await.unwrap(), id);
    assert_ne!(db::upsert_cdn_settings(&db, &hash, ".jpg", &settings()).await.unwrap(), id);
    let found = db::find_cdn_settings_by_hash(&db, &hash).await.unwrap().unwrap();
    assert_eq!(serve::settings_hash(&found, ImageType::Poster, None), hash);
}
