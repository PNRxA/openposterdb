//! Images carry an `ETag`, and a client that sends it back in `If-None-Match` gets
//! a 304 instead of the image it already has.
//!
//! The title and its artwork are pre-seeded and ratings are off, so nothing touches
//! the network.

mod common;

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use axum::body::Body;
use axum::http::{header, HeaderMap, Method, Request, StatusCode};
use openposterdb_api::cache;
use openposterdb_api::id::{MediaType, ResolvedId};
use openposterdb_api::services::db::ImageSize;
use openposterdb_api::services::fanart::FanartImages;
use openposterdb_api::AppState;
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use tower::ServiceExt;

const POSTER: &str = "/t0-free-rpdb/imdb/poster-default/tt7777777.jpg?ratings_limit=0";

struct Server {
    app: axum::Router,
    state: Arc<AppState>,
    dir: tempfile::TempDir,
}

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: bytes::Bytes,
}

impl Answer {
    fn etag(&self) -> &str {
        self.headers[header::ETAG].to_str().unwrap()
    }
}

fn jpeg(red: u8) -> Vec<u8> {
    let img = image::RgbImage::from_pixel(200, 300, image::Rgb([red, 30, 30]));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img).write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
    out.into_inner()
}

async fn server(enable_cdn_redirects: bool) -> Server {
    let dir = tempfile::tempdir().unwrap();
    let (app, state) = common::setup_test_app_with_options(common::TestAppOptions {
        cache_dir_override: Some(dir.path().to_string_lossy().into_owned()),
        free_key_enabled: Some(true),
        enable_cdn_redirects,
        ..Default::default()
    })
    .await;
    let resolved = ResolvedId {
        imdb_id: Some("tt7777777".into()),
        tmdb_id: 777_777,
        tvdb_id: None,
        media_type: MediaType::Movie,
        poster_path: Some("/base.jpg".into()),
        release_date: None,
        episode: None,
    };
    state.id_cache.insert("imdb/tt7777777".into(), resolved.clone()).await;
    // A title without artwork.
    state.id_cache.insert("imdb/tt404".into(), ResolvedId { poster_path: None, ..resolved }).await;
    let s = Server { app, state, dir };
    s.set_artwork(200).await;
    s
}

impl Server {
    async fn set_artwork(&self, red: u8) {
        for size in [ImageSize::Medium, ImageSize::Large] {
            let path = cache::base_poster_path(&self.state.config.cache_dir, "/base.jpg", size.tmdb_size()).unwrap();
            cache::write(&path, &jpeg(red)).await.unwrap();
        }
    }

    /// `known` are the values of `If-None-Match` headers.
    async fn send(&self, method: Method, uri: &str, known: &[&str]) -> Answer {
        let mut req = Request::builder().method(method).uri(uri);
        for value in known {
            req = req.header(header::IF_NONE_MATCH, *value);
        }
        let res = self.app.clone().oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
        let (parts, body) = res.into_parts();
        let body = axum::body::to_bytes(body, usize::MAX).await.unwrap();
        Answer { status: parts.status, headers: parts.headers, body }
    }

    async fn get(&self, uri: &str, known: &[&str]) -> Answer {
        self.send(Method::GET, uri, known).await
    }

    /// The `/c/` address of the poster.
    async fn cdn_address(&self) -> String {
        self.get(POSTER, &[]).await.headers[header::LOCATION].to_str().unwrap().to_string()
    }

    fn forget(&self) {
        self.state.image_mem_cache.invalidate_all();
        self.state.image_inflight.invalidate_all();
    }

    /// `[hits, renders, redirects, client_errors]` counted so far.
    async fn totals(&self) -> [i64; 4] {
        self.state.usage.flush(&self.state.db).await.unwrap();
        let sql = "SELECT SUM(hits), SUM(renders), SUM(redirects), SUM(client_errors) FROM usage_images";
        let row = self.state.db.query_one(Statement::from_string(DbBackend::Sqlite, sql)).await.unwrap().unwrap();
        [0, 1, 2, 3].map(|i| row.try_get_by_index(i).unwrap())
    }
}

#[tokio::test]
async fn etag_depends_on_the_image_alone() {
    let s = server(false).await;
    let rendered = s.get(POSTER, &[]).await;
    assert_eq!(rendered.status, StatusCode::OK);
    let etag = rendered.etag();
    // Strong, i.e. without `W/`.
    assert!(etag.len() == 34 && etag.starts_with('"') && etag.ends_with('"'), "{etag}");
    assert_eq!(s.get(POSTER, &[]).await.etag(), etag, "from memory");
    s.forget();
    assert_eq!(s.get(POSTER, &[]).await.etag(), etag, "from disk");
    let other = s.get(&format!("{POSTER}&imageSize=large"), &[]).await;
    assert_eq!(other.status, StatusCode::OK);
    assert_ne!(other.etag(), etag);
}

#[tokio::test]
async fn matching_etags_are_answered_without_the_image() {
    for cdn in [false, true] {
        let s = server(cdn).await;
        let uri = if cdn { s.cdn_address().await } else { POSTER.to_string() };
        let full = s.get(&uri, &[]).await;
        let etag = full.etag();
        let weak = format!("W/{etag}");
        let list = format!("\"a\", W/\"b,c\" ,{weak},\"d\"");
        let cases: [&[&str]; 6] = [&[etag], &[&weak], &[&list], &["*"], &["\"a\"", etag], &["\"a\", *"]];
        for known in cases {
            let res = s.get(&uri, known).await;
            assert_eq!(res.status, StatusCode::NOT_MODIFIED, "{known:?}");
            assert!(res.body.is_empty(), "{known:?}");
            assert_eq!(res.etag(), etag, "{known:?}");
            assert_eq!(res.headers[header::CACHE_CONTROL], full.headers[header::CACHE_CONTROL], "{known:?}");
            assert!(!res.headers.contains_key(header::CONTENT_TYPE), "{known:?}");
        }
    }
}

#[tokio::test]
async fn other_etags_get_the_image() {
    let s = server(false).await;
    let full = s.get(POSTER, &[]).await;
    let etag = full.etag();
    let bare = etag.trim_matches('"');
    let cases = ["\"a\"", "W/\"a\", \"b\"", "", "\"*\"", bare, &format!("\"a,{bare}\""), &format!("w/{etag}")];
    for known in cases {
        let res = s.get(POSTER, &[known]).await;
        assert_eq!(res.status, StatusCode::OK, "{known}");
        assert_eq!(res.body, full.body, "{known}");
    }
}

#[tokio::test]
async fn head_requests() {
    let s = server(false).await;
    let full = s.get(POSTER, &[]).await;
    let len = full.body.len().to_string();
    for (known, status) in [("\"a\"", StatusCode::OK), (full.etag(), StatusCode::NOT_MODIFIED)] {
        let res = s.send(Method::HEAD, POSTER, &[known]).await;
        assert_eq!(res.status, status);
        assert!(res.body.is_empty());
        assert_eq!(res.etag(), full.etag());
        assert_eq!(res.headers[header::CONTENT_LENGTH], len.as_str(), "that of the image");
    }
}

#[tokio::test]
async fn changed_image_has_another_etag() {
    let s = server(false).await;
    let old = s.get(POSTER, &[]).await;
    s.set_artwork(20).await;
    let dir = s.dir.path().join("posters/imdb");
    let file = std::fs::read_dir(dir).unwrap().next().unwrap().unwrap().path();
    let long_ago = SystemTime::now() - Duration::from_secs(10 * 24 * 3600);
    std::fs::File::options().write(true).open(file).unwrap().set_modified(long_ago).unwrap();
    s.forget();
    // The stale image is still the one the client has. This refreshes it.
    assert_eq!(s.get(POSTER, &[old.etag()]).await.status, StatusCode::NOT_MODIFIED);
    while s.state.refresh_locks.iter().next().is_some() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let new = s.get(POSTER, &[old.etag()]).await;
    assert_eq!(new.status, StatusCode::OK);
    assert_ne!(new.etag(), old.etag());
    assert_ne!(new.body, old.body);
    assert_eq!(s.get(POSTER, &[new.etag()]).await.status, StatusCode::NOT_MODIFIED);
}

#[tokio::test]
async fn counted_by_how_the_image_was_found() {
    let s = server(false).await;
    let etag = s.get(POSTER, &[]).await.etag().to_string();
    assert_eq!(s.totals().await, [0, 1, 0, 0]);
    assert_eq!(s.get(POSTER, &[&etag]).await.status, StatusCode::NOT_MODIFIED);
    assert_eq!(s.totals().await, [1, 1, 0, 0]);

    // The client still has it, but here it has to be made again.
    s.forget();
    std::fs::remove_dir_all(s.dir.path().join("posters")).unwrap();
    assert_eq!(s.get(POSTER, &[&etag]).await.status, StatusCode::NOT_MODIFIED);
    assert_eq!(s.totals().await, [1, 2, 0, 0]);
}

#[tokio::test]
async fn redirects_and_errors_stay_as_they_are() {
    let s = server(true).await;
    let redirect = s.get(POSTER, &["*"]).await;
    assert_eq!(redirect.status, StatusCode::FOUND);
    assert!(!redirect.headers.contains_key(header::ETAG));
    assert_eq!(s.totals().await, [0, 0, 1, 0]);
    let unknown = s.get(&format!("/c/{:032x}/imdb/poster-default/tt7777777.jpg", 1), &["*"]).await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);

    let s = server(false).await;
    s.get(POSTER, &[]).await;
    let bad_key = POSTER.replace("t0-free-rpdb", &"0".repeat(64));
    for (uri, status) in [(bad_key, StatusCode::UNAUTHORIZED), (POSTER.replace("7777777", "404"), StatusCode::NOT_FOUND)] {
        let res = s.get(&uri, &["*"]).await;
        assert_eq!(res.status, status);
        assert!(!res.headers.contains_key(header::ETAG));
    }
    assert_eq!(s.totals().await, [0, 1, 0, 2]);
}

/// Posters with fanart.tv as the preferred source share a render in their own way.
#[tokio::test]
async fn requests_that_share_a_fanart_render_get_the_same_etag() {
    let s = server(false).await;
    let no_art = FanartImages { posters: vec![], logos: vec![], backdrops: vec![] };
    s.state.fanart_cache.insert("movie:777777".into(), Arc::new(no_art)).await;
    let held = s.state.render_semaphore.acquire_many(4).await.unwrap();
    let uri = format!("{POSTER}&image_source=f");
    let requests = async { tokio::join!(s.get(&uri, &[]), s.get(&uri, &[])) };
    let release = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        drop(held);
    };
    let ((a, b), ()) = tokio::join!(requests, release);
    assert_eq!(a.status, StatusCode::OK);
    assert_eq!(a.body, b.body);
    assert_eq!(a.etag(), b.etag());
}
