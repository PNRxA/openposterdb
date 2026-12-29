//! Requests answered from the image caches do as little database work as
//! possible: a memory hit needs none at all, and the `available_ratings` row is
//! not rewritten when nothing about it changed. The CDN `max-age`, which depends
//! on the stored release date, must stay right throughout.
//!
//! ID resolution, ratings and base posters are pre-seeded, so nothing touches
//! the network.

mod common;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use openposterdb_api::cache::{self, AvailableRatingsEntry, ImageType, MemCacheEntry, PersistedRatings};
use openposterdb_api::handlers::admin;
use openposterdb_api::id::{MediaType, ResolvedId};
use openposterdb_api::image::serve;
use openposterdb_api::services::db::{ImageSize, ImageSource, RenderSettings};
use openposterdb_api::services::fanart::FanartImages;
use openposterdb_api::services::ratings::{RatingBadge, RatingSource, RatingsResult};
use openposterdb_api::AppState;
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use tower::ServiceExt;

const ID: &str = "tt7777777";
const ID_KEY: &str = "imdb/tt7777777";
const TMDB_ID: u64 = 777_777;
const HASH: &str = "testhash";
/// Older than `ratings_max_age_secs`, so its images never go stale.
const OLD_DATE: &str = "2000-01-01";
const YEAR: u64 = 365 * 24 * 3600;
/// `max-age` when the release date is unknown.
const DAY: u64 = 24 * 3600;

async fn setup(external_cache_only: bool) -> (axum::Router, Arc<AppState>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let (app, state) = common::setup_test_app_with_options(common::TestAppOptions {
        cache_dir_override: Some(dir.path().to_string_lossy().into_owned()),
        external_cache_only,
        // Mounts the `/c/` routes.
        enable_cdn_redirects: true,
        ..Default::default()
    })
    .await;
    (app, state, dir)
}

/// No ratings, so no provider lookups and no `available_ratings` row.
fn settings() -> RenderSettings {
    let mut s = RenderSettings {
        ratings_limit: 0,
        logo_ratings_limit: 0,
        backdrop_ratings_limit: 0,
        episode_ratings_limit: 0,
        ..RenderSettings::default()
    };
    // The handlers resolve these before building the cache key.
    s.poster_badge_direction = s.poster_badge_direction.resolve(s.poster_position);
    s.poster_badge_style = s.poster_badge_style.resolve(s.poster_badge_direction);
    s.episode_badge_direction = s.episode_badge_direction.resolve(s.episode_position);
    s.episode_badge_style = s.episode_badge_style.resolve(s.episode_badge_direction);
    s
}

/// Cache key, file path and `/c/` URL of one kind's image under [`settings`].
fn target(state: &AppState, kind: ImageType) -> (String, PathBuf, String) {
    let (variant, route, ext) = match kind {
        ImageType::Poster => ("", "poster-default", "jpg"),
        ImageType::Logo => ("_l_t_en", "logo-default", "png"),
        ImageType::Backdrop => ("_b_t", "backdrop-default", "jpg"),
        ImageType::Episode => ("", "episode-default", "jpg"),
    };
    let suffix = serve::settings_cache_suffix_with_ratings(&settings(), kind, None, "@");
    let value = format!("{ID}{variant}{suffix}");
    let path = cache::typed_cache_path(&state.config.cache_dir, kind, "imdb", &value).unwrap();
    (format!("imdb/{value}"), path, format!("/c/{HASH}/imdb/{route}/{ID}.{ext}"))
}

async fn register_settings(state: &AppState) {
    state.settings_hash_registry.insert(HASH.into(), Arc::new(settings())).await;
}

/// GET a `/c/` URL and return its body and `max-age`.
async fn cdn_get(app: &axum::Router, uri: &str) -> (bytes::Bytes, u64) {
    let req = Request::builder().uri(uri).body(Body::empty()).unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK, "{uri}");
    let cc = res.headers()[header::CACHE_CONTROL].to_str().unwrap().to_string();
    let max_age = cc.split("max-age=").nth(1).unwrap().split(',').next().unwrap().parse().unwrap();
    let body = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
    (body, max_age)
}

/// From here on, any database access fails.
async fn close_db(state: &AppState) {
    state.db.clone().close().await.unwrap();
}

/// Pretend this entry was last checked over a minute ago.
async fn insert_old_mem_entry(state: &AppState, key: &str, release_date: Option<&str>) {
    let entry = MemCacheEntry {
        bytes: bytes::Bytes::from_static(b"in memory"),
        release_date: release_date.map(Into::into),
        last_checked: Instant::now().checked_sub(Duration::from_secs(120)).unwrap(),
        address_known: Default::default(),
    };
    state.image_mem_cache.insert(key.to_string(), entry).await;
}

/// Write a cached file last modified ten days ago.
async fn write_old_file(path: &PathBuf) {
    cache::write(path, b"on disk").await.unwrap();
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(10 * DAY))
        .unwrap();
}

fn jpeg() -> Vec<u8> {
    let img = image::RgbImage::from_pixel(200, 300, image::Rgb([200, 30, 30]));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img).write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
    out.into_inner()
}

/// Seed everything needed to render the title's poster from its TMDB art.
async fn seed_title(state: &AppState, release_date: &str) {
    let resolved = ResolvedId {
        imdb_id: Some(ID.into()),
        tmdb_id: TMDB_ID,
        tvdb_id: None,
        media_type: MediaType::Movie,
        poster_path: Some("/base.jpg".into()),
        release_date: Some(release_date.into()),
        episode: None,
    };
    state.id_cache.insert(ID_KEY.into(), resolved).await;
    let no_art = FanartImages { posters: vec![], logos: vec![], backdrops: vec![] };
    state.fanart_cache.insert(format!("movie:{TMDB_ID}"), Arc::new(no_art)).await;
    let base = cache::base_poster_path(&state.config.cache_dir, "/base.jpg", ImageSize::Medium.tmdb_size()).unwrap();
    cache::write(&base, &jpeg()).await.unwrap();
}

async fn wait_until(mut cond: impl FnMut() -> bool) -> bool {
    for _ in 0..400 {
        if cond() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    false
}

// --- release date and memory hits ---

#[tokio::test]
async fn disk_hit_then_memory_hit_without_database_keep_max_age() {
    let (app, state, _dir) = setup(false).await;
    register_settings(&state).await;
    let kinds = [ImageType::Poster, ImageType::Logo, ImageType::Backdrop, ImageType::Episode];
    for kind in kinds {
        let (key, path, uri) = target(&state, kind);
        cache::write(&path, b"on disk").await.unwrap();
        cache::upsert_meta_db(&state.db, &key, Some(OLD_DATE), kind).await.unwrap();
        assert_eq!(cdn_get(&app, &uri).await, ("on disk".into(), YEAR), "disk hit: {kind:?}");
    }
    close_db(&state).await;
    for kind in kinds {
        let (_, path, uri) = target(&state, kind);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(cdn_get(&app, &uri).await, ("on disk".into(), YEAR), "memory hit: {kind:?}");
    }
}

#[tokio::test]
async fn unknown_release_date_keeps_short_max_age() {
    let (app, state, _dir) = setup(false).await;
    register_settings(&state).await;
    let (key, path, uri) = target(&state, ImageType::Poster);
    cache::write(&path, b"on disk").await.unwrap();
    cache::upsert_meta_db(&state.db, &key, None, ImageType::Poster).await.unwrap();
    assert_eq!(cdn_get(&app, &uri).await.1, DAY);
    close_db(&state).await;
    assert_eq!(cdn_get(&app, &uri).await.1, DAY);
}

#[tokio::test]
async fn generated_image_is_served_from_memory_without_database() {
    let (app, state, _dir) = setup(false).await;
    register_settings(&state).await;
    seed_title(&state, OLD_DATE).await;
    let (_, _, uri) = target(&state, ImageType::Poster);
    let (generated, max_age) = cdn_get(&app, &uri).await;
    assert_eq!(max_age, YEAR);
    close_db(&state).await;
    assert_eq!(cdn_get(&app, &uri).await, (generated, YEAR));
}

#[tokio::test]
async fn external_cache_only_memory_hit_needs_no_database() {
    let (app, state, _dir) = setup(true).await;
    register_settings(&state).await;
    let (key, _, uri) = target(&state, ImageType::Poster);
    // There are no files to recheck in this mode, however old the entry is.
    insert_old_mem_entry(&state, &key, Some(OLD_DATE)).await;
    close_db(&state).await;
    assert_eq!(cdn_get(&app, &uri).await, ("in memory".into(), YEAR));
}

// --- recheck of older memory entries ---

#[tokio::test]
async fn recheck_refreshes_a_stale_image_in_the_background() {
    let (app, state, _dir) = setup(false).await;
    register_settings(&state).await;
    seed_title(&state, OLD_DATE).await;
    let (key, path, uri) = target(&state, ImageType::Poster);
    write_old_file(&path).await;
    // No release date, so a ten-day-old file is stale.
    cache::upsert_meta_db(&state.db, &key, None, ImageType::Poster).await.unwrap();
    insert_old_mem_entry(&state, &key, None).await;

    assert_eq!(cdn_get(&app, &uri).await, ("in memory".into(), DAY));
    assert!(wait_until(|| std::fs::read(&path).unwrap() != b"on disk").await, "file was not re-rendered");
    // The refreshed entry carries the date that was stored with it.
    assert!(wait_until(|| !state.refresh_locks.contains_key(&key)).await);
    let entry = state.image_mem_cache.get(&key).await.unwrap();
    assert_eq!(entry.release_date.as_deref(), Some(OLD_DATE));
    assert_ne!(entry.bytes, "in memory");
}

#[tokio::test]
async fn recheck_picks_up_the_stored_release_date() {
    let (app, state, _dir) = setup(false).await;
    register_settings(&state).await;
    let (key, path, uri) = target(&state, ImageType::Poster);
    write_old_file(&path).await;
    cache::upsert_meta_db(&state.db, &key, Some(OLD_DATE), ImageType::Poster).await.unwrap();
    insert_old_mem_entry(&state, &key, None).await;

    assert_eq!(cdn_get(&app, &uri).await.1, YEAR);
    assert!(!state.refresh_locks.contains_key(&key), "an old title never goes stale");
    let entry = state.image_mem_cache.get(&key).await.unwrap();
    assert!(entry.last_checked.elapsed() < Duration::from_secs(60));
}

#[tokio::test]
async fn recheck_keeps_the_known_date_when_the_database_fails() {
    let (app, state, _dir) = setup(false).await;
    register_settings(&state).await;
    let (key, path, uri) = target(&state, ImageType::Poster);
    write_old_file(&path).await;
    insert_old_mem_entry(&state, &key, Some(OLD_DATE)).await;
    close_db(&state).await;

    assert_eq!(cdn_get(&app, &uri).await.1, YEAR);
    assert!(!state.refresh_locks.contains_key(&key));
}

#[tokio::test]
async fn recheck_of_a_missing_file_does_not_refresh() {
    let (app, state, _dir) = setup(false).await;
    register_settings(&state).await;
    let (key, _, uri) = target(&state, ImageType::Poster);
    insert_old_mem_entry(&state, &key, None).await;
    assert_eq!(cdn_get(&app, &uri).await.0, "in memory");
    assert!(!state.refresh_locks.contains_key(&key));
}

#[tokio::test]
async fn is_stale_uses_file_age() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.jpg");
    assert!(!cache::is_stale(&path, 1).await, "missing file");
    write_old_file(&path).await;
    assert!(cache::is_stale(&path, DAY).await);
    assert!(!cache::is_stale(&path, 11 * DAY).await);
    assert!(!cache::is_stale(&path, 0).await, "0 means never stale");
}

// --- available_ratings writes ---

/// Marks a row this process has not rewritten.
const SENTINEL: i64 = 1;

async fn set_sentinel(state: &AppState) {
    let sql = format!("UPDATE available_ratings SET updated_at = {SENTINEL}");
    assert_eq!(state.db.execute_unprepared(&sql).await.unwrap().rows_affected(), 1);
}

/// `(sources, updated_at, release_date)` of the title's row.
async fn ratings_row(state: &AppState) -> Option<(String, i64, Option<String>)> {
    let sql = "SELECT sources, updated_at, release_date FROM available_ratings WHERE id_key = ?";
    let row = state
        .db
        .query_one(Statement::from_sql_and_values(DbBackend::Sqlite, sql, [ID_KEY.into()]))
        .await
        .unwrap()?;
    Some((
        row.try_get("", "sources").unwrap(),
        row.try_get("", "updated_at").unwrap(),
        row.try_get("", "release_date").unwrap(),
    ))
}

async fn seed_ratings(state: &AppState, sources: &[RatingSource]) {
    let badges = sources.iter().map(|&source| RatingBadge { source, value: "80".into() }).collect();
    let result = RatingsResult { badges, ..Default::default() };
    state.ratings_cache.insert(format!("{TMDB_ID}/movie"), result).await;
}

/// A fanart-preferred poster always goes through ID and ratings resolution,
/// and so through the `available_ratings` write.
async fn fanart_request(state: &AppState) {
    let settings = RenderSettings { image_source: ImageSource::Fanart, ..RenderSettings::default() };
    serve::handle_inner(state, "imdb", &format!("{ID}.jpg"), settings, None).await.unwrap();
}

/// A title whose row was just written by a first request, then marked.
async fn setup_ratings() -> (Arc<AppState>, tempfile::TempDir) {
    let (_app, state, dir) = setup(false).await;
    seed_title(&state, OLD_DATE).await;
    seed_ratings(&state, &[RatingSource::Imdb]).await;
    fanart_request(&state).await;
    assert_eq!(ratings_row(&state).await.unwrap().0, "i");
    set_sentinel(&state).await;
    (state, dir)
}

async fn assert_rewritten(state: &AppState, sources: &str, release_date: &str) {
    let (s, updated_at, date) = ratings_row(state).await.expect("row should exist");
    assert_ne!(updated_at, SENTINEL, "row was not rewritten");
    assert_eq!((s.as_str(), date.as_deref()), (sources, Some(release_date)));
}

#[tokio::test]
async fn repeat_requests_do_not_rewrite_ratings_row() {
    let (state, _dir) = setup_ratings().await;
    for _ in 0..3 {
        fanart_request(&state).await;
    }
    assert_eq!(ratings_row(&state).await.unwrap().1, SENTINEL);
}

#[tokio::test]
async fn changed_sources_rewrite_ratings_row() {
    let (state, _dir) = setup_ratings().await;
    seed_ratings(&state, &[RatingSource::Imdb, RatingSource::Tmdb]).await;
    fanart_request(&state).await;
    let sources = ratings_row(&state).await.unwrap().0;
    assert_ne!(sources, "i");
    assert_rewritten(&state, &sources, OLD_DATE).await;
}

#[tokio::test]
async fn changed_release_date_rewrites_ratings_row() {
    let (state, _dir) = setup_ratings().await;
    seed_title(&state, "2001-02-03").await;
    fanart_request(&state).await;
    assert_rewritten(&state, "i", "2001-02-03").await;
}

#[tokio::test]
async fn entry_loaded_from_database_is_rewritten() {
    let (state, _dir) = setup_ratings().await;
    // What a restart leaves behind: the row is known, but not as our own write.
    let loaded = AvailableRatingsEntry { sources: Some("i".into()), is_expired: false, persisted: None };
    state.available_ratings_cache.insert(ID_KEY.into(), loaded).await;
    fanart_request(&state).await;
    assert_rewritten(&state, "i", OLD_DATE).await;
}

#[tokio::test]
async fn write_older_than_the_window_is_repeated() {
    let (state, _dir) = setup_ratings().await;
    let at = Instant::now().checked_sub(Duration::from_secs(601)).unwrap();
    let persisted = Some(PersistedRatings { release_date: Some(OLD_DATE.into()), at });
    let entry = AvailableRatingsEntry { sources: Some("i".into()), is_expired: false, persisted };
    state.available_ratings_cache.insert(ID_KEY.into(), entry).await;
    fanart_request(&state).await;
    assert_rewritten(&state, "i", OLD_DATE).await;
}

#[tokio::test]
async fn window_never_exceeds_the_shortest_stale_interval() {
    let (state, _dir) = setup_ratings().await;
    let mut st = (*state).clone();
    st.config.ratings_min_stale_secs = 0;
    fanart_request(&st).await;
    assert_rewritten(&st, "i", OLD_DATE).await;
}

#[tokio::test]
async fn failed_write_updates_memory_but_is_not_marked_persisted() {
    let (state, _dir) = setup_ratings().await;
    seed_ratings(&state, &[RatingSource::Tmdb]).await;
    close_db(&state).await;
    fanart_request(&state).await;
    let entry = state.available_ratings_cache.get(ID_KEY).await.unwrap();
    assert!(entry.sources.is_some_and(|s| s != "i"));
    assert!(entry.persisted.is_none());
}

#[tokio::test]
async fn title_purge_and_clear_all_force_a_rewrite() {
    use axum::extract::{Path, Query, State};
    let (state, _dir) = setup_ratings().await;

    let _ = admin::purge_poster(
        State(state.clone()),
        Path(("imdb".into(), ID.into())),
        Query(admin::PurgeQuery { scope: admin::PurgeScope::Title }),
    )
    .await
    .unwrap();
    assert!(ratings_row(&state).await.is_none());
    seed_title(&state, OLD_DATE).await;
    fanart_request(&state).await;
    assert_rewritten(&state, "i", OLD_DATE).await;

    let _ = admin::purge_all(State(state.clone()), Query(admin::PurgeAllQuery { ratings_index: true })).await.unwrap();
    assert!(ratings_row(&state).await.is_none());
    seed_title(&state, OLD_DATE).await;
    seed_ratings(&state, &[RatingSource::Imdb]).await;
    fanart_request(&state).await;
    assert_rewritten(&state, "i", OLD_DATE).await;
}
