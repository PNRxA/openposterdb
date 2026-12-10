//! A bare TVDB id can be both a series id and an episode id (issue #84):
//! TVDB 79168 is Friends and also the Quantum Leap S4E1 episode, and TMDB's
//! `/find` returns both. The poster endpoint must serve the series; the episode
//! endpoint must serve the episode.
//!
//! TMDB's API is a local mock and the base images are pre-seeded on disk in
//! distinct colours, so the rendered output shows which title was resolved.

mod common;

use std::sync::Arc;

use axum::extract::Path;
use axum::routing::get;
use axum::Json;
use openposterdb_api::cache;
use openposterdb_api::image::serve;
use openposterdb_api::services::db::{ImageSize, RenderSettings};
use openposterdb_api::services::tmdb::TmdbClient;
use openposterdb_api::AppState;
use serde_json::{json, Value};

const FRIENDS_POSTER: &str = "/friends.jpg";
const QUANTUM_LEAP_POSTER: &str = "/quantum-leap.jpg";
const QUANTUM_LEAP_S4E1_STILL: &str = "/ql-s4e1.jpg";
const QUANTUM_LEAP_S1E2_STILL: &str = "/ql-s1e2.jpg";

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

async fn setup() -> (Arc<AppState>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let (_app, state) = common::setup_test_app_with_options(common::TestAppOptions {
        cache_dir_override: Some(dir.path().to_string_lossy().into_owned()),
        disable_fanart: true,
        ..Default::default()
    })
    .await;
    let mut st = (*state).clone();
    st.tmdb = TmdbClient::new("test".into(), reqwest::Client::new()).with_api_base(&mock_tmdb().await);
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
    (state, dir)
}

fn settings() -> RenderSettings {
    // No ratings → no ratings-provider calls.
    RenderSettings { ratings_limit: 0, episode_ratings_limit: 0, ..RenderSettings::default() }
}

/// Assert the image's centre pixel is close to `rgb`.
fn assert_centre(bytes: &[u8], rgb: [u8; 3], what: &str) {
    let img = image::load_from_memory(bytes).unwrap().to_rgb8();
    let px = img.get_pixel(img.width() / 2, img.height() / 2).0;
    let close = px.iter().zip(rgb).all(|(a, b)| a.abs_diff(b) < 40);
    assert!(close, "{what}: centre pixel {px:?}, expected ~{rgb:?}");
}

#[tokio::test]
async fn poster_endpoint_prefers_series_for_colliding_tvdb_id() {
    let (state, _dir) = setup().await;
    let (bytes, _) = serve::handle_inner(&state, "tvdb", "79168.jpg", settings(), None).await.unwrap();
    assert_centre(&bytes, GREEN, "tvdb/79168 poster should be Friends");
}

#[tokio::test]
async fn episode_endpoint_prefers_episode_for_colliding_tvdb_id() {
    let (state, _dir) = setup().await;
    let (bytes, _) = serve::handle_episode_inner(&state, "tvdb", "79168.jpg", settings(), None).await.unwrap();
    assert_centre(&bytes, BLUE, "tvdb/79168 episode should be the Quantum Leap S4E1 still");
}

#[tokio::test]
async fn poster_and_episode_endpoints_share_state_without_crosstalk() {
    let (state, _dir) = setup().await;
    // Episode first, so its resolution is cached before the poster request.
    let (ep, _) = serve::handle_episode_inner(&state, "tvdb", "79168.jpg", settings(), None).await.unwrap();
    assert_centre(&ep, BLUE, "episode");
    let (poster, _) = serve::handle_inner(&state, "tvdb", "79168.jpg", settings(), None).await.unwrap();
    assert_centre(&poster, GREEN, "poster after episode");
    let (ep, _) = serve::handle_episode_inner(&state, "tvdb", "79168.jpg", settings(), None).await.unwrap();
    assert_centre(&ep, BLUE, "episode after poster");
}

#[tokio::test]
async fn poster_endpoint_still_uplifts_non_colliding_tvdb_episode_id() {
    let (state, _dir) = setup().await;
    let (bytes, _) = serve::handle_inner(&state, "tvdb", "555.jpg", settings(), None).await.unwrap();
    assert_centre(&bytes, RED, "tvdb/555 poster should be the parent series (Quantum Leap)");
}
