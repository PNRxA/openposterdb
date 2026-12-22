//! A title with no logo in the requested language or English gets one in its
//! original language, then the top-ranked one, instead of a 404 (issue #92).
//!
//! TMDB (API and image CDN) is a local mock; any other request is refused.

mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::extract::{Path, Query};
use axum::http::{Request, StatusCode};
use axum::response::IntoResponse;
use axum::routing::get;
use axum::Json;
use openposterdb_api::services::tmdb::TmdbClient;
use serde_json::{json, Value};
use tower::ServiceExt;

type Requested = Arc<Mutex<Vec<String>>>;

fn logo(lang: &str, vote: f64) -> Value {
    json!({"file_path": format!("/{lang}.png"), "iso_639_1": lang, "vote_average": vote})
}

/// TMDB listing `logos`, filtered by `include_image_language` like the real
/// API. The CDN 404s for `broken` and records every file it is asked for.
async fn mock_tmdb(original_language: &'static str, logos: Vec<Value>, broken: &'static str) -> (String, Requested) {
    let requested = Requested::default();
    let log = requested.clone();
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgba8(200, 50).write_to(&mut png, image::ImageFormat::Png).unwrap();
    let png = png.into_inner();
    let app = axum::Router::new()
        .route("/find/{id}", get(|| async { Json(json!({"tv_results": [{"id": 1}]})) }))
        .route(
            "/tv/{id}",
            get(move || async move { Json(json!({"vote_average": 8.4, "original_language": original_language})) }),
        )
        .route(
            "/tv/{id}/images",
            get(move |Query(q): Query<HashMap<String, String>>| async move {
                let mut logos = logos;
                if let Some(langs) = q.get("include_image_language") {
                    logos.retain(|l| langs.split(',').any(|x| l["iso_639_1"] == x));
                }
                Json(json!({"logos": logos}))
            }),
        )
        .route(
            "/t/p/{size}/{file}",
            get(move |Path((_, file)): Path<(String, String)>| async move {
                log.lock().unwrap().push(file.clone());
                if file == broken { StatusCode::NOT_FOUND.into_response() } else { png.into_response() }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(axum::serve(listener, app).into_future());
    (format!("http://{addr}"), requested)
}

/// Request the logo in `lang`; returns the status and the files downloaded.
async fn fetch_logo(lang: &str, original: &'static str, logos: Vec<Value>, broken: &'static str) -> (StatusCode, Vec<String>) {
    let dir = tempfile::tempdir().unwrap();
    let (_app, state) = common::setup_test_app_with_options(common::TestAppOptions {
        cache_dir_override: Some(dir.path().to_string_lossy().into_owned()),
        disable_fanart: true,
        ..Default::default()
    })
    .await;
    let (base, requested) = mock_tmdb(original, logos, broken).await;
    let proxy = reqwest::Proxy::custom(|url| (url.host_str() != Some("127.0.0.1")).then_some("http://127.0.0.1:9"));
    let http = reqwest::Client::builder().proxy(proxy).build().unwrap();
    let mut st = (*state).clone();
    st.tmdb = TmdbClient::new("test".into(), http)
        .with_api_base(&base)
        .with_image_base(&format!("{base}/t/p"));
    let app = openposterdb_api::build_app(Arc::new(st));
    let token = common::setup_admin(&app).await;

    let admin_req = |uri: &str, method: &str, body: Value| {
        Request::builder()
            .method(method)
            .uri(uri)
            .header("content-type", "application/json")
            .header("authorization", format!("Bearer {token}"))
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    let res = app
        .clone()
        .oneshot(admin_req("/api/admin/settings", "PUT", json!({"image_source": "t", "free_api_key_enabled": true})))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let req = Request::builder()
        .uri(format!("/t0-free-rpdb/imdb/logo-default/tt47723123.png?lang={lang}"))
        .body(Body::empty())
        .unwrap();
    let status = app.oneshot(req).await.unwrap().status();
    let requested = requested.lock().unwrap().clone();
    (status, requested)
}

#[tokio::test]
async fn uses_original_language_over_higher_ranked() {
    let logos = vec![logo("zh", 9.0), logo("tr", 3.0)];
    let (status, files) = fetch_logo("en", "tr", logos, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(files, ["tr.png"]);
}

#[tokio::test]
async fn uses_top_ranked_without_original_language_logo() {
    let logos = vec![logo("ar", 2.0), logo("zh", 9.0)];
    let (status, files) = fetch_logo("en", "tr", logos, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(files, ["zh.png"]);
}

#[tokio::test]
async fn prefers_english_over_original_language() {
    let logos = vec![logo("tr", 9.0), logo("en", 1.0)];
    let (status, files) = fetch_logo("fr", "tr", logos, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(files, ["en.png"]);
}

#[tokio::test]
async fn no_logos_is_404() {
    let (status, files) = fetch_logo("en", "tr", vec![], "").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(files.is_empty());
}

/// A failed download of the English logo must not cache a foreign one instead.
#[tokio::test]
async fn failed_english_download_does_not_use_foreign_logo() {
    let logos = vec![logo("en", 1.0), logo("tr", 9.0)];
    let (status, files) = fetch_logo("en", "tr", logos, "en.png").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(files.iter().all(|f| f == "en.png"), "{files:?}");
}
