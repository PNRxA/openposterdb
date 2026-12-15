//! A TMDB id TMDB doesn't have is a 404, not a 500: TMDB's API answers 404 for
//! e.g. `/tv/{id}` with an unknown id, and that must reach the client as "not
//! found" rather than an internal server error (issue #86).
//!
//! TMDB is a local mock and the base poster is pre-seeded on disk.
//! Any request that is not to the mock is refused (see `offline_http`).

mod common;

use std::sync::Arc;

use axum::extract::Path;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::Json;
use openposterdb_api::cache;
use openposterdb_api::error::AppError;
use openposterdb_api::image::serve;
use openposterdb_api::services::db::{ImageSize, RenderSettings};
use openposterdb_api::services::tmdb::TmdbClient;
use openposterdb_api::AppState;
use serde_json::json;

const SERIES_TMDB: u64 = 335840;
const SERIES_POSTER: &str = "/monster.jpg";
const GREEN: [u8; 3] = [30, 200, 30];

/// TMDB: `/tv/335840` exists; every other series 404s like the real API.
async fn mock_tmdb() -> String {
    let app = axum::Router::new().route(
        "/tv/{id}",
        get(|Path(id): Path<u64>| async move {
            if id != SERIES_TMDB {
                let body = json!({"success": false, "status_code": 34, "status_message": "The resource you requested could not be found."});
                return (StatusCode::NOT_FOUND, Json(body)).into_response();
            }
            Json(json!({
                "poster_path": SERIES_POSTER,
                "first_air_date": "2022-09-21",
                "external_ids": {"imdb_id": null, "tvdb_id": null}
            }))
            .into_response()
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(axum::serve(listener, app).into_future());
    format!("http://{addr}")
}

/// An HTTP client that only reaches the local mock; every other request goes
/// to a dead proxy and fails, so nothing can hit the real network.
fn offline_http() -> reqwest::Client {
    let proxy = reqwest::Proxy::custom(|url| (url.host_str() != Some("127.0.0.1")).then_some("http://127.0.0.1:9"));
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
    let state = Arc::new(st);

    // Base poster already downloaded, so no image CDN traffic.
    let p = cache::base_poster_path(&state.config.cache_dir, SERIES_POSTER, ImageSize::Medium.tmdb_size()).unwrap();
    cache::write(&p, &jpeg(GREEN, 200, 300)).await.unwrap();
    (state, dir)
}

fn settings() -> RenderSettings {
    // No ratings → no ratings-provider calls.
    RenderSettings { ratings_limit: 0, ..RenderSettings::default() }
}

fn status(err: AppError) -> StatusCode {
    err.into_response().status()
}

#[tokio::test]
async fn tmdb_series_id_tmdb_does_not_have_is_404_not_500() {
    let (state, _dir) = setup().await;
    let err = serve::handle_inner(&state, "tmdb", "series-999999.jpg", settings(), None).await.unwrap_err();
    assert_eq!(status(err), StatusCode::NOT_FOUND);
    // The existing series is served.
    serve::handle_inner(&state, "tmdb", &format!("series-{SERIES_TMDB}.jpg"), settings(), None).await.unwrap();
}
