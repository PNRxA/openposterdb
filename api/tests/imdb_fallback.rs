//! TMDB's `/find` has no match for some IMDb ids even though TMDB has the
//! title (issue #86: tt13207736). With MDBList configured, the poster endpoint
//! resolves those through MDBList's IMDb → TMDB mapping; without it, it keeps
//! returning 404. A TMDB id TMDB doesn't have is a 404, not a 500.
//!
//! TMDB and MDBList are local mocks and the base poster is pre-seeded on disk.
//! Any request that is not to a mock is refused (see `offline_http`).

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
use openposterdb_api::services::mdblist::MdblistClient;
use openposterdb_api::services::tmdb::TmdbClient;
use openposterdb_api::AppState;
use serde_json::json;

const MONSTER_IMDB: &str = "tt13207736";
const MONSTER_TMDB: u64 = 335840;
const MONSTER_POSTER: &str = "/monster.jpg";
const GREEN: [u8; 3] = [30, 200, 30];

async fn serve_mock(app: axum::Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(axum::serve(listener, app).into_future());
    format!("http://{addr}")
}

/// TMDB: `/find` knows no IMDb ids; `/tv/335840` exists without an IMDb id;
/// every other series 404s like the real API.
async fn mock_tmdb() -> String {
    serve_mock(
        axum::Router::new()
            .route("/find/{id}", get(|| async { Json(json!({})) }))
            .route(
                "/tv/{id}",
                get(|Path(id): Path<u64>| async move {
                    if id != MONSTER_TMDB {
                        let body = json!({"success": false, "status_code": 34, "status_message": "The resource you requested could not be found."});
                        return (StatusCode::NOT_FOUND, Json(body)).into_response();
                    }
                    Json(json!({
                        "poster_path": MONSTER_POSTER,
                        "first_air_date": "2022-09-21",
                        "external_ids": {"imdb_id": null, "tvdb_id": null}
                    }))
                    .into_response()
                }),
            ),
    )
    .await
}

/// MDBList: maps tt13207736 to the TMDB series; everything else is unknown.
async fn mock_mdblist() -> String {
    serve_mock(axum::Router::new().route(
        "/imdb/{kind}/{id}",
        get(|Path((kind, id)): Path<(String, String)>| async move {
            if (kind.as_str(), id.as_str()) != ("show", MONSTER_IMDB) {
                return StatusCode::NOT_FOUND.into_response();
            }
            Json(json!({"type": "show", "ids": {"imdb": MONSTER_IMDB, "tmdb": MONSTER_TMDB, "tvdb": 389492}})).into_response()
        }),
    ))
    .await
}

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

async fn setup(with_mdblist: bool) -> (Arc<AppState>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let (_app, state) = common::setup_test_app_with_options(common::TestAppOptions {
        cache_dir_override: Some(dir.path().to_string_lossy().into_owned()),
        disable_fanart: true,
        ..Default::default()
    })
    .await;
    let mut st = (*state).clone();
    st.tmdb = TmdbClient::new("test".into(), offline_http()).with_api_base(&mock_tmdb().await);
    if with_mdblist {
        st.mdblist = Some(MdblistClient::new("test".into(), offline_http()).with_api_base(&mock_mdblist().await));
    }
    let state = Arc::new(st);

    // Base poster already downloaded, so no image CDN traffic.
    let p = cache::base_poster_path(&state.config.cache_dir, MONSTER_POSTER, ImageSize::Medium.tmdb_size()).unwrap();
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
async fn imdb_id_tmdb_cannot_find_is_served_via_mdblist() {
    let (state, _dir) = setup(true).await;
    let (bytes, _) = serve::handle_inner(&state, "imdb", &format!("{MONSTER_IMDB}.jpg"), settings(), None).await.unwrap();
    let img = image::load_from_memory(&bytes).unwrap().to_rgb8();
    let px = img.get_pixel(img.width() / 2, img.height() / 2).0;
    assert!(px.iter().zip(GREEN).all(|(a, b)| a.abs_diff(b) < 40), "centre pixel {px:?}");
}

#[tokio::test]
async fn imdb_id_tmdb_cannot_find_is_404_without_mdblist() {
    let (state, _dir) = setup(false).await;
    let err = serve::handle_inner(&state, "imdb", &format!("{MONSTER_IMDB}.jpg"), settings(), None).await.unwrap_err();
    assert_eq!(status(err), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn imdb_id_unknown_to_mdblist_is_404() {
    let (state, _dir) = setup(true).await;
    let err = serve::handle_inner(&state, "imdb", "tt0000001.jpg", settings(), None).await.unwrap_err();
    assert_eq!(status(err), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn tmdb_series_id_tmdb_does_not_have_is_404_not_500() {
    let (state, _dir) = setup(false).await;
    let err = serve::handle_inner(&state, "tmdb", "series-999999.jpg", settings(), None).await.unwrap_err();
    assert_eq!(status(err), StatusCode::NOT_FOUND);
    // The existing series is served.
    serve::handle_inner(&state, "tmdb", &format!("series-{MONSTER_TMDB}.jpg"), settings(), None).await.unwrap();
}
