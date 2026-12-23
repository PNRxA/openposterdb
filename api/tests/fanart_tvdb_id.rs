//! Fanart.tv keys TV art by TheTVDB id, so a series must never be looked up on
//! fanart with its TMDB id (a different id namespace → another show's art).
//!
//! TMDB and the fanart API/asset host are local mocks; the TMDB base posters are
//! pre-seeded on disk. Any request that is not to a mock is refused (see
//! `offline_http`).

mod common;

use std::sync::{Arc, Mutex};

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use openposterdb_api::AppState;
use openposterdb_api::cache;
use openposterdb_api::id::{MediaType, ResolvedId};
use openposterdb_api::image::serve;
use openposterdb_api::services::db::{ImageSize, ImageSource, RenderSettings};
use openposterdb_api::services::fanart::FanartClient;
use openposterdb_api::services::tmdb::TmdbClient;
use serde_json::json;

/// Series TMDB has no TVDB id for.
const NO_TVDB_TMDB: u64 = 1001;
/// Series with a TVDB id.
const WITH_TVDB_TMDB: u64 = 1002;
const TVDB_ID: u64 = 81189;
/// Series whose TMDB external_ids lookup fails (5xx).
const TMDB_FAILS: u64 = 1003;
/// An IMDb id resolved (pre-seeded) to `TMDB_FAILS` without a TVDB id, as IMDb
/// resolution does for series.
const IMDB_ID: &str = "tt0100300";

const TMDB_POSTER: &str = "/tmdb-series.jpg";
const GREEN: [u8; 3] = [30, 200, 30];
const BLUE: [u8; 3] = [30, 30, 200];

/// TMDB: `/tv/{id}` with the external_ids above; `TMDB_FAILS` answers 503.
async fn mock_tmdb() -> String {
    let app = axum::Router::new().route(
        "/tv/{id}",
        get(|Path(id): Path<u64>| async move {
            let tvdb_id = match id {
                NO_TVDB_TMDB => None,
                WITH_TVDB_TMDB => Some(TVDB_ID),
                TMDB_FAILS => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
                _ => return StatusCode::NOT_FOUND.into_response(),
            };
            Json(json!({
                "poster_path": TMDB_POSTER,
                "first_air_date": "2000-01-01",
                "external_ids": {"imdb_id": null, "tvdb_id": tvdb_id}
            }))
            .into_response()
        }),
    );
    serve_mock(app).await
}

/// Fanart: `/tv/{id}` answers every id with a poster (as fanart would for some
/// show) and records the ids asked for; `/asset.jpg` serves a blue JPEG.
async fn mock_fanart() -> (String, Arc<Mutex<Vec<u64>>>) {
    let requested = Arc::new(Mutex::new(Vec::new()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let asset_url = format!("{base}/asset.jpg");
    let app = axum::Router::new()
        .route(
            "/tv/{id}",
            get(|State((asset_url, requested)): State<(String, Arc<Mutex<Vec<u64>>>)>, Path(id): Path<u64>| async move {
                requested.lock().unwrap().push(id);
                Json(json!({
                    "tvposter": [{"id": format!("fa{id}"), "url": asset_url, "lang": "en", "likes": "1"}]
                }))
            }),
        )
        .route("/asset.jpg", get(|| async { jpeg(BLUE, 200, 300) }))
        .with_state((asset_url, requested.clone()));
    tokio::spawn(axum::serve(listener, app).into_future());
    (base, requested)
}

async fn serve_mock(app: axum::Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(axum::serve(listener, app).into_future());
    format!("http://{addr}")
}

/// An HTTP client that only reaches the local mocks; every other request goes
/// to a dead proxy and fails, so nothing can hit the real network.
fn offline_http() -> reqwest::Client {
    let proxy = reqwest::Proxy::custom(|url| {
        (url.host_str() != Some("127.0.0.1")).then_some("http://127.0.0.1:9")
    });
    reqwest::Client::builder().proxy(proxy).build().unwrap()
}

fn jpeg(rgb: [u8; 3], w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbImage::from_pixel(w, h, image::Rgb(rgb));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut out, image::ImageFormat::Jpeg)
        .unwrap();
    out.into_inner()
}

async fn setup() -> (Arc<AppState>, Arc<Mutex<Vec<u64>>>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let (_app, state) = common::setup_test_app_with_options(common::TestAppOptions {
        cache_dir_override: Some(dir.path().to_string_lossy().into_owned()),
        ..Default::default()
    })
    .await;
    let (fanart_base, requested) = mock_fanart().await;
    let mut st = (*state).clone();
    st.tmdb = TmdbClient::new("test".into(), offline_http()).with_api_base(&mock_tmdb().await);
    st.fanart = Some(FanartClient::new("test".into(), offline_http()).with_api_base(&fanart_base));
    let state = Arc::new(st);

    state
        .id_cache
        .insert(
            format!("imdb/{IMDB_ID}"),
            ResolvedId {
                imdb_id: Some(IMDB_ID.into()),
                tmdb_id: TMDB_FAILS,
                tvdb_id: None,
                media_type: MediaType::Tv,
                poster_path: Some(TMDB_POSTER.into()),
                release_date: Some("2000-01-01".into()),
                episode: None,
            },
        )
        .await;

    // TMDB base poster already downloaded, so no image CDN traffic.
    let p = cache::base_poster_path(
        &state.config.cache_dir,
        TMDB_POSTER,
        ImageSize::Medium.tmdb_size(),
    )
    .unwrap();
    cache::write(&p, &jpeg(GREEN, 200, 300)).await.unwrap();
    (state, requested, dir)
}

fn fanart_settings() -> RenderSettings {
    RenderSettings {
        image_source: ImageSource::Fanart,
        // No ratings → no ratings-provider calls.
        ratings_limit: 0,
        logo_ratings_limit: 0,
        ..RenderSettings::default()
    }
}

/// Colour at the centre of a rendered poster (no badges with ratings_limit 0).
fn center_rgb(bytes: &[u8]) -> [u8; 3] {
    let img = image::load_from_memory(bytes).unwrap().to_rgb8();
    img.get_pixel(img.width() / 2, img.height() / 2).0
}

fn is_green(rgb: [u8; 3]) -> bool {
    rgb[1] > 150 && rgb[0] < 100 && rgb[2] < 100
}

fn is_blue(rgb: [u8; 3]) -> bool {
    rgb[2] > 150 && rgb[0] < 100 && rgb[1] < 100
}

#[tokio::test]
async fn series_without_tvdb_id_skips_fanart_and_serves_tmdb_art() {
    let (state, requested, _dir) = setup().await;
    let id = format!("series-{NO_TVDB_TMDB}");

    let serve::Served { bytes, .. } = serve::handle_inner(
        &state,
        "tmdb",
        &format!("{id}.jpg"),
        fanart_settings(),
        None,
    )
    .await
    .expect("served from the TMDB fallback");
    assert!(
        is_green(center_rgb(&bytes)),
        "expected TMDB art, got {:?}",
        center_rgb(&bytes)
    );
    assert!(
        requested.lock().unwrap().is_empty(),
        "fanart must not be queried with the TMDB id: {:?}",
        requested.lock().unwrap()
    );

    // Recorded like "fanart has no art" (rechecked hourly), not as a failure.
    state.fanart_negative.run_pending_tasks().await;
    assert!(
        state
            .fanart_negative
            .get(&format!("tmdb/{id}_f_en_neg"))
            .await
            .is_some()
    );
    assert!(
        state
            .fanart_failed
            .get(&format!("tmdb/{id}_f_err"))
            .await
            .is_none()
    );
}

#[tokio::test]
async fn series_with_tvdb_id_uses_fanart() {
    let (state, requested, _dir) = setup().await;

    let serve::Served { bytes, .. } = serve::handle_inner(
        &state,
        "tmdb",
        &format!("series-{WITH_TVDB_TMDB}.jpg"),
        fanart_settings(),
        None,
    )
    .await
    .expect("served from fanart");
    assert!(
        is_blue(center_rgb(&bytes)),
        "expected fanart art, got {:?}",
        center_rgb(&bytes)
    );
    assert_eq!(
        *requested.lock().unwrap(),
        vec![TVDB_ID],
        "fanart is queried with the TVDB id"
    );
}

#[tokio::test]
async fn failed_tvdb_id_lookup_is_a_transient_fanart_failure() {
    let (state, requested, _dir) = setup().await;

    let serve::Served { bytes, .. } = serve::handle_inner(
        &state,
        "imdb",
        &format!("{IMDB_ID}.jpg"),
        fanart_settings(),
        None,
    )
    .await
    .expect("served from the TMDB fallback");
    assert!(
        is_green(center_rgb(&bytes)),
        "expected TMDB art, got {:?}",
        center_rgb(&bytes)
    );
    assert!(
        requested.lock().unwrap().is_empty(),
        "fanart must not be queried with the TMDB id: {:?}",
        requested.lock().unwrap()
    );

    // Recorded as a short-lived failure, not negative-cached as "no art".
    state.fanart_failed.run_pending_tasks().await;
    assert!(
        state
            .fanart_failed
            .get(&format!("imdb/{IMDB_ID}_f_err"))
            .await
            .is_some()
    );
    assert!(
        state
            .fanart_negative
            .get(&format!("imdb/{IMDB_ID}_f_en_neg"))
            .await
            .is_none()
    );
}
