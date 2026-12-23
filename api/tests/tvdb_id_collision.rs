//! A bare TVDB id can be both a series id and an episode id (issue #84):
//! TVDB 79168 is Friends and also the Quantum Leap S4E1 episode, and TMDB's
//! `/find` returns both. The poster endpoint must serve the series; the episode
//! endpoint must serve the episode, and logos/backdrops must be the series'.
//!
//! TMDB's API is a local mock and the base images are pre-seeded on disk in
//! distinct colours, so the rendered output shows which title was resolved.
//! The mock TMDB has no logo/backdrop art, so those come from the fanart
//! fallback, with its metadata pre-seeded in memory and its assets on disk.
//! Any request that is not to the mock is refused (see `offline_http`).

mod common;

use std::sync::Arc;

use axum::extract::Path;
use axum::routing::get;
use axum::Json;
use openposterdb_api::cache;
use openposterdb_api::image::serve::{self, LogoBackdropKind};
use openposterdb_api::services::fanart::{FanartClient, FanartImages, FanartPoster};
use openposterdb_api::services::db::{ImageSize, RenderSettings};
use openposterdb_api::services::tmdb::TmdbClient;
use openposterdb_api::AppState;
use serde_json::{json, Value};

const FRIENDS_POSTER: &str = "/friends.jpg";
const QUANTUM_LEAP_POSTER: &str = "/quantum-leap.jpg";
const QUANTUM_LEAP_S4E1_STILL: &str = "/ql-s4e1.jpg";
const QUANTUM_LEAP_S1E2_STILL: &str = "/ql-s1e2.jpg";

const FRIENDS_TVDB: u64 = 79168;
/// What the mock's `/tv/1592` reports as Quantum Leap's TVDB id.
const QUANTUM_LEAP_TVDB: u64 = 1592 + 100_000;

const GREEN: [u8; 3] = [30, 200, 30];
const RED: [u8; 3] = [200, 30, 30];
const BLUE: [u8; 3] = [30, 30, 200];

async fn mock_tmdb() -> String {
    let app = axum::Router::new()
        .route(
            "/find/{id}",
            get(|Path(id): Path<String>| async move {
                Json(match id.as_str() {
                    // Friends (series) and Quantum Leap S4E1 (episode).
                    "79168" => json!({
                        "tv_results": [{"id": 1668, "poster_path": FRIENDS_POSTER}],
                        "tv_episode_results": [{"show_id": 1592, "season_number": 4, "episode_number": 1, "still_path": QUANTUM_LEAP_S4E1_STILL}]
                    }),
                    // Episode id that collides with nothing.
                    "555" => json!({
                        "tv_episode_results": [{"show_id": 1592, "season_number": 1, "episode_number": 2, "still_path": QUANTUM_LEAP_S1E2_STILL}]
                    }),
                    _ => json!({}),
                })
            }),
        )
        .route(
            "/tv/{id}",
            get(|Path(id): Path<u64>| async move {
                let poster = match id {
                    1668 => FRIENDS_POSTER,
                    1592 => QUANTUM_LEAP_POSTER,
                    _ => return Json(Value::Null),
                };
                Json(json!({
                    "poster_path": poster,
                    "first_air_date": "1990-01-01",
                    "external_ids": {"imdb_id": format!("tt{id}"), "tvdb_id": id + 100_000}
                }))
            }),
        )
        // No TMDB logos/backdrops for anything: those fall back to fanart.
        .route("/tv/{id}/images", get(|| async { Json(json!({})) }))
        .route(
            "/tv/{id}/season/{season}/episode/{episode}",
            get(|Path((_id, season, episode)): Path<(u64, u32, u32)>| async move {
                let still = if (season, episode) == (4, 1) { QUANTUM_LEAP_S4E1_STILL } else { QUANTUM_LEAP_S1E2_STILL };
                Json(json!({
                    "still_path": still,
                    "air_date": "1990-01-01",
                    "external_ids": {"imdb_id": format!("tt-s{season}e{episode}")}
                }))
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(axum::serve(listener, app).into_future());
    format!("http://{addr}")
}

fn jpeg(rgb: [u8; 3], w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbImage::from_pixel(w, h, image::Rgb(rgb));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut out, image::ImageFormat::Jpeg)
        .unwrap();
    out.into_inner()
}

/// A transparent PNG with an opaque `rgb` block in the middle, like a logo.
fn logo_png(rgb: [u8; 3]) -> Vec<u8> {
    let (w, h) = (400, 160);
    let img = image::RgbaImage::from_fn(w, h, |x, y| {
        let inside = (w / 4..w * 3 / 4).contains(&x) && (h / 4..h * 3 / 4).contains(&y);
        if inside { image::Rgba([rgb[0], rgb[1], rgb[2], 255]) } else { image::Rgba([0, 0, 0, 0]) }
    });
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

/// An HTTP client that only reaches the local mock; every other request goes
/// to a dead proxy and fails, so nothing can hit the real network.
fn offline_http() -> reqwest::Client {
    let proxy = reqwest::Proxy::custom(|url| (url.host_str() != Some("127.0.0.1")).then_some("http://127.0.0.1:9"));
    reqwest::Client::builder().proxy(proxy).build().unwrap()
}

fn fanart_art(id: &str) -> Vec<FanartPoster> {
    vec![FanartPoster { id: id.into(), url: format!("https://assets.fanart.tv/{id}"), lang: "en".into(), likes: "1".into() }]
}

async fn setup() -> (Arc<AppState>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let (_app, state) = common::setup_test_app_with_options(common::TestAppOptions {
        cache_dir_override: Some(dir.path().to_string_lossy().into_owned()),
        disable_fanart: true,
        ..Default::default()
    })
    .await;
    let mut st = (*state).clone();
    st.tmdb = TmdbClient::new("test".into(), offline_http()).with_api_base(&mock_tmdb().await);
    st.fanart = Some(FanartClient::new("test".into(), offline_http()));
    let state = Arc::new(st);

    // Base images already downloaded, so no image CDN traffic.
    let size = ImageSize::Medium.tmdb_size();
    for (path, rgb, w, h) in [
        (FRIENDS_POSTER, GREEN, 200, 300),
        (QUANTUM_LEAP_POSTER, RED, 200, 300),
        (QUANTUM_LEAP_S4E1_STILL, BLUE, 300, 169),
        (QUANTUM_LEAP_S1E2_STILL, BLUE, 300, 169),
    ] {
        let p = cache::base_poster_path(&state.config.cache_dir, path, size).unwrap();
        cache::write(&p, &jpeg(rgb, w, h)).await.unwrap();
    }

    // Fanart metadata already fetched, and its assets already downloaded.
    for (tvdb, name, rgb) in [(FRIENDS_TVDB, "friends", GREEN), (QUANTUM_LEAP_TVDB, "ql", RED)] {
        let (logo, backdrop) = (format!("{name}-logo"), format!("{name}-backdrop"));
        let images = FanartImages { posters: vec![], logos: fanart_art(&logo), backdrops: fanart_art(&backdrop) };
        state.fanart_cache.insert(format!("tv:{tvdb}"), Arc::new(images)).await;
        let p = cache::base_fanart_path(&state.config.cache_dir, &logo, "png").unwrap();
        cache::write(&p, &logo_png(rgb)).await.unwrap();
        let p = cache::base_fanart_path(&state.config.cache_dir, &backdrop, "jpg").unwrap();
        // Already the Medium backdrop width, so rendering skips the resize.
        cache::write(&p, &jpeg(rgb, 1920, 1080)).await.unwrap();
    }
    (state, dir)
}

fn settings() -> RenderSettings {
    // No ratings → no ratings-provider calls.
    RenderSettings {
        ratings_limit: 0,
        episode_ratings_limit: 0,
        logo_ratings_limit: 0,
        backdrop_ratings_limit: 0,
        ..RenderSettings::default()
    }
}

/// Assert the image's centre pixel is close to `rgb`.
fn assert_centre(bytes: &[u8], rgb: [u8; 3], what: &str) {
    let img = image::load_from_memory(bytes).unwrap().to_rgb8();
    let px = img.get_pixel(img.width() / 2, img.height() / 2).0;
    let close = px.iter().zip(rgb).all(|(a, b)| a.abs_diff(b) < 40);
    assert!(close, "{what}: centre pixel {px:?}, expected ~{rgb:?}");
}

/// Assert the mean colour of the image's opaque pixels is close to `rgb`
/// (logos are mostly transparent, so the centre pixel alone proves little).
fn assert_opaque_colour(bytes: &[u8], rgb: [u8; 3], what: &str) {
    let img = image::load_from_memory(bytes).unwrap().to_rgba8();
    let opaque: Vec<_> = img.pixels().filter(|p| p.0[3] == 255).collect();
    assert!(!opaque.is_empty(), "{what}: no opaque pixels");
    let mean = |c: usize| (opaque.iter().map(|p| p.0[c] as usize).sum::<usize>() / opaque.len()) as u8;
    let px = [mean(0), mean(1), mean(2)];
    let close = px.iter().zip(rgb).all(|(a, b)| a.abs_diff(b) < 40);
    assert!(close, "{what}: mean opaque colour {px:?}, expected ~{rgb:?}");
}

#[tokio::test]
async fn poster_endpoint_prefers_series_for_colliding_tvdb_id() {
    let (state, _dir) = setup().await;
    let serve::Served { bytes, .. } = serve::handle_inner(&state, "tvdb", "79168.jpg", settings(), None).await.unwrap();
    assert_centre(&bytes, GREEN, "tvdb/79168 poster should be Friends");
}

#[tokio::test]
async fn episode_endpoint_prefers_episode_for_colliding_tvdb_id() {
    let (state, _dir) = setup().await;
    let serve::Served { bytes, .. } = serve::handle_episode_inner(&state, "tvdb", "79168.jpg", settings(), None).await.unwrap();
    assert_centre(&bytes, BLUE, "tvdb/79168 episode should be the Quantum Leap S4E1 still");
}

#[tokio::test]
async fn poster_and_episode_endpoints_share_state_without_crosstalk() {
    let (state, _dir) = setup().await;
    // Episode first, so its resolution is cached before the poster request.
    let serve::Served { bytes: ep, .. } = serve::handle_episode_inner(&state, "tvdb", "79168.jpg", settings(), None).await.unwrap();
    assert_centre(&ep, BLUE, "episode");
    let serve::Served { bytes: poster, .. } = serve::handle_inner(&state, "tvdb", "79168.jpg", settings(), None).await.unwrap();
    assert_centre(&poster, GREEN, "poster after episode");
    let serve::Served { bytes: ep, .. } = serve::handle_episode_inner(&state, "tvdb", "79168.jpg", settings(), None).await.unwrap();
    assert_centre(&ep, BLUE, "episode after poster");
}

#[tokio::test]
async fn poster_endpoint_still_uplifts_non_colliding_tvdb_episode_id() {
    let (state, _dir) = setup().await;
    let serve::Served { bytes, .. } = serve::handle_inner(&state, "tvdb", "555.jpg", settings(), None).await.unwrap();
    assert_centre(&bytes, RED, "tvdb/555 poster should be the parent series (Quantum Leap)");
}

#[tokio::test]
async fn logo_endpoint_prefers_series_for_colliding_tvdb_id() {
    let (state, _dir) = setup().await;
    let serve::Served { bytes, .. } =
        serve::handle_logo_backdrop_inner(&state, "tvdb", "79168.png", &settings(), LogoBackdropKind::Logo, None).await.unwrap();
    assert_opaque_colour(&bytes, GREEN, "tvdb/79168 logo should be Friends");
}

#[tokio::test]
async fn backdrop_endpoint_prefers_series_for_colliding_tvdb_id() {
    let (state, _dir) = setup().await;
    let serve::Served { bytes, .. } =
        serve::handle_logo_backdrop_inner(&state, "tvdb", "79168.jpg", &settings(), LogoBackdropKind::Backdrop, None).await.unwrap();
    assert_centre(&bytes, GREEN, "tvdb/79168 backdrop should be Friends");
}
