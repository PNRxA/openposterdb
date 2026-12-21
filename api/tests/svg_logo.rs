//! TMDB's top-ranked logo can be an `.svg`, which we can't decode. We request
//! the CDN's `.png` rendition of it instead of failing with a 500 (issue #90).
//!
//! TMDB (API and image CDN) is a local mock.
//! Any request that is not to the mock is refused (see `offline_http`).

mod common;

use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::extract::Path;
use axum::http::{header, Request, StatusCode};
use axum::response::IntoResponse;
use axum::routing::get;
use axum::Json;
use http_body_util::BodyExt;
use openposterdb_api::services::tmdb::TmdbClient;
use serde_json::json;
use tower::ServiceExt;

const IMDB: &str = "tt11280740";
const TMDB: u64 = 95396;
const GREEN: [u8; 4] = [30, 200, 30, 255];
const SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="50"/>"#;

type Requested = Arc<Mutex<Vec<String>>>;

/// TMDB with an SVG as the title's top logo and a PNG second. The CDN answers
/// `/{size}/top.png` with `top_png` and records every path it is asked for.
async fn mock_tmdb(top_png: Vec<u8>) -> (String, Requested) {
    let requested = Requested::default();
    let log = requested.clone();
    let app = axum::Router::new()
        .route("/find/{id}", get(|| async { Json(json!({"tv_results": [{"id": TMDB}]})) }))
        .route("/tv/{id}", get(|| async { Json(json!({"vote_average": 8.4})) }))
        .route(
            "/tv/{id}/images",
            get(|| async {
                Json(json!({"logos": [
                    {"file_path": "/top.svg", "iso_639_1": "en", "vote_average": 9.0},
                    {"file_path": "/second.png", "iso_639_1": "en", "vote_average": 5.0},
                ]}))
            }),
        )
        .route(
            "/t/p/{size}/{file}",
            get(move |Path((size, file)): Path<(String, String)>| async move {
                log.lock().unwrap().push(format!("/{size}/{file}"));
                match file.as_str() {
                    "top.svg" => ([(header::CONTENT_TYPE, "image/svg+xml")], SVG.to_vec()).into_response(),
                    "top.png" => ([(header::CONTENT_TYPE, "image/png")], top_png).into_response(),
                    _ => StatusCode::NOT_FOUND.into_response(),
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(axum::serve(listener, app).into_future());
    (format!("http://{addr}"), requested)
}

/// An HTTP client that only reaches the local mock; every other request goes
/// to a dead proxy and fails, so nothing can hit the real network.
fn offline_http() -> reqwest::Client {
    let proxy = reqwest::Proxy::custom(|url| (url.host_str() != Some("127.0.0.1")).then_some("http://127.0.0.1:9"));
    reqwest::Client::builder().proxy(proxy).build().unwrap()
}

fn png(rgba: [u8; 4], w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(w, h, image::Rgba(rgba));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

/// `POST /api/admin/logos/imdb/{IMDB}/fetch`; returns the response and the
/// paths requested from the image CDN.
async fn fetch_logo(top_png: Vec<u8>) -> (StatusCode, Vec<u8>, Vec<String>) {
    let dir = tempfile::tempdir().unwrap();
    let (_app, state) = common::setup_test_app_with_options(common::TestAppOptions {
        cache_dir_override: Some(dir.path().to_string_lossy().into_owned()),
        disable_fanart: true,
        ..Default::default()
    })
    .await;
    let (base, requested) = mock_tmdb(top_png).await;
    let mut st = (*state).clone();
    st.tmdb = TmdbClient::new("test".into(), offline_http())
        .with_api_base(&base)
        .with_image_base(&format!("{base}/t/p"));
    let app = openposterdb_api::build_app(Arc::new(st));
    let token = common::setup_admin(&app).await;

    let req = Request::builder()
        .method("POST")
        .uri(format!("/api/admin/logos/imdb/{IMDB}/fetch"))
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let res = app.oneshot(req).await.unwrap();
    let status = res.status();
    let body = res.into_body().collect().await.unwrap().to_bytes().to_vec();
    let requested = requested.lock().unwrap().clone();
    (status, body, requested)
}

#[tokio::test]
async fn svg_logo_is_fetched_as_png() {
    let (status, body, requested) = fetch_logo(png(GREEN, 200, 50)).await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    assert_eq!(requested, ["/w780/top.png"]);
    let logo = image::load_from_memory_with_format(&body, image::ImageFormat::Png).unwrap().to_rgba8();
    assert_eq!(logo.get_pixel(logo.width() / 2, 10).0, GREEN);
}

/// If the CDN hands back something we can't decode anyway, the logo is treated
/// as missing rather than surfacing as an internal server error.
#[tokio::test]
async fn undecodable_logo_is_404_not_500() {
    let (status, _, requested) = fetch_logo(SVG.to_vec()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(requested, ["/w780/top.png"]);
}
