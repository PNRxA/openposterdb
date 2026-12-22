//! A title with no logo in the requested language or English gets one in its
//! original language, then the top-ranked one, instead of a 404 (issue #92).
//!
//! TMDB and fanart.tv (APIs and image CDNs) are a local mock; any other request
//! is refused.

mod common;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use axum::Json;
use axum::body::Body;
use axum::extract::{Path, Query};
use axum::http::{Request, StatusCode};
use axum::response::IntoResponse;
use axum::routing::get;
use openposterdb_api::services::fanart::FanartClient;
use openposterdb_api::services::tmdb::TmdbClient;
use serde_json::{Value, json};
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
    image::DynamicImage::new_rgba8(200, 50)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let png = png.into_inner();
    let app = axum::Router::new()
        .route("/find/{id}", get(|| async { Json(json!({"tv_results": [{"id": 1}]})) }))
        .route(
            "/tv/{id}",
            get(move || async move { Json(json!({"vote_average": 8.4, "original_language": original_language, "external_ids": {"tvdb_id": 2}})) }),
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

/// fanart.tv listing a logo per language in `langs`, or a 503 while `down`.
/// Assets are served by the TMDB mock's CDN, as `fanart-{lang}.png`.
async fn mock_fanart(langs: &'static [&'static str], cdn: String, down: Arc<AtomicBool>) -> String {
    let app = axum::Router::new().route(
        "/tv/{id}",
        get(move || async move {
            if down.load(Ordering::Relaxed) {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            }
            let logos: Vec<Value> = langs
                .iter()
                .map(|l| json!({"id": format!("1{l}"), "url": format!("{cdn}/t/p/w780/fanart-{l}.png"), "lang": l, "likes": "1"}))
                .collect();
            Json(json!({"hdtvlogo": logos})).into_response()
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(axum::serve(listener, app).into_future());
    format!("http://{addr}")
}

/// Request the logo in `lang`; returns the status and the files downloaded.
async fn fetch_logo(
    lang: &str,
    original: &'static str,
    logos: Vec<Value>,
    broken: &'static str,
) -> (StatusCode, Vec<String>) {
    let server = Server::start(original, logos, broken, None).await;
    let status = server.get_logo(lang, "t").await;
    (status, server.downloads())
}

struct Server {
    app: axum::Router,
    state: Arc<openposterdb_api::AppState>,
    requested: Requested,
    fanart_down: Arc<AtomicBool>,
    dir: tempfile::TempDir,
}

impl Server {
    async fn get_logo(&self, lang: &str, source: &str) -> StatusCode {
        let req = Request::builder()
            .uri(format!(
                "/t0-free-rpdb/imdb/logo-default/tt47723123.png?lang={lang}&image_source={source}"
            ))
            .body(Body::empty())
            .unwrap();
        self.app.clone().oneshot(req).await.unwrap().status()
    }

    fn downloads(&self) -> Vec<String> {
        self.requested.lock().unwrap().clone()
    }

    /// `fanart` is the languages fanart.tv has a logo in; `None` disables it.
    async fn start(
        original: &'static str,
        logos: Vec<Value>,
        broken: &'static str,
        fanart: Option<&'static [&'static str]>,
    ) -> Self {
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
        st.tmdb = TmdbClient::new("test".into(), http.clone())
            .with_api_base(&base)
            .with_image_base(&format!("{base}/t/p"));
        let fanart_down = Arc::new(AtomicBool::new(false));
        if let Some(langs) = fanart {
            let fanart_base = mock_fanart(langs, base, fanart_down.clone()).await;
            st.fanart = Some(FanartClient::new("test".into(), http).with_api_base(&fanart_base));
        }
        let state = Arc::new(st);
        let app = openposterdb_api::build_app(state.clone());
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
            .oneshot(admin_req(
                "/api/admin/settings",
                "PUT",
                json!({"image_source": "t", "free_api_key_enabled": true}),
            ))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);

        Self {
            app,
            state,
            requested,
            fanart_down,
            dir,
        }
    }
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

/// The original language wins over any other, even from the other source.
#[tokio::test]
async fn original_language_from_secondary_source_beats_foreign_from_primary() {
    let server = Server::start("de", vec![logo("sk", 9.0)], "", Some(&["de"])).await;
    assert_eq!(server.get_logo("en", "t").await, StatusCode::OK);
    assert_eq!(server.downloads(), ["fanart-de.png"]);

    let server = Server::start("ko", vec![logo("ko", 1.0)], "", Some(&["ru"])).await;
    assert_eq!(server.get_logo("en", "f").await, StatusCode::OK);
    assert_eq!(server.downloads(), ["ko.png"]);
}

#[tokio::test]
async fn preferred_source_goes_first_at_each_step() {
    for (source, original, expected) in [
        ("t", "de", "de.png"),
        ("f", "de", "fanart-de.png"),
        ("t", "ja", "de.png"),
        ("f", "ja", "fanart-de.png"),
    ] {
        let server = Server::start(original, vec![logo("de", 1.0)], "", Some(&["de"])).await;
        assert_eq!(server.get_logo("en", source).await, StatusCode::OK);
        assert_eq!(server.downloads(), [expected], "source={source} original={original}");
    }
}

fn find_png(dir: &std::path::Path) -> Option<std::path::PathBuf> {
    std::fs::read_dir(dir).ok()?.flatten().find_map(|e| {
        let p = e.path();
        if p.is_dir() { find_png(&p) } else { Some(p) }
    })
}

/// While fanart.tv is down, a refresh keeps the cached English logo from it
/// rather than replacing it with a foreign one from TMDB; it recovers later.
#[tokio::test]
async fn refresh_during_fanart_outage_keeps_cached_logo() {
    let server = Server::start("tr", vec![logo("tr", 9.0)], "", Some(&["en"])).await;
    assert_eq!(server.get_logo("en", "t").await, StatusCode::OK);
    assert_eq!(server.downloads(), ["fanart-en.png"]);

    let rendered = find_png(&server.dir.path().join("logos")).unwrap();
    let age_cache = || {
        std::fs::write(&rendered, b"cached").unwrap();
        let old = std::time::SystemTime::UNIX_EPOCH;
        std::fs::File::options()
            .write(true)
            .open(&rendered)
            .unwrap()
            .set_modified(old)
            .unwrap();
        server.state.image_mem_cache.invalidate_all();
        server.state.fanart_cache.invalidate_all();
    };

    server.fanart_down.store(true, Ordering::Relaxed);
    age_cache();
    assert_eq!(server.get_logo("en", "t").await, StatusCode::OK);
    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
    assert_eq!(std::fs::read(&rendered).unwrap(), b"cached");
    assert_eq!(server.downloads(), ["fanart-en.png"]);

    // Same steps with fanart back up do refresh, so the check above is real.
    server.fanart_down.store(false, Ordering::Relaxed);
    age_cache();
    assert_eq!(server.get_logo("en", "t").await, StatusCode::OK);
    for _ in 0..50 {
        if std::fs::read(&rendered).unwrap() != b"cached" {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("cached logo was not refreshed");
}
