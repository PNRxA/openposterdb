mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use tower::ServiceExt;

#[tokio::test]
async fn stats_requires_auth() {
    let (app, _state) = common::setup_test_app().await;

    let req = Request::builder()
        .uri("/api/admin/stats")
        .body(Body::empty())
        .unwrap();

    let res = app.oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn stats_returns_counts() {
    let (app, _state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;

    let req = Request::builder()
        .uri("/api/admin/stats")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();

    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let body = res.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();

    assert_eq!(json["total_images"], 0);
    assert_eq!(json["total_posters"], 0);
    assert_eq!(json["total_logos"], 0);
    assert_eq!(json["total_backdrops"], 0);
    assert_eq!(json["total_episodes"], 0);
    assert_eq!(json["total_api_keys"], 0);
    assert!(json["mem_cache_entries"].is_number());
    assert!(json["id_cache_entries"].is_number());
    assert!(json["ratings_cache_entries"].is_number());
    assert!(json["image_mem_cache_mb"].is_number());
}

#[tokio::test]
async fn list_posters_requires_auth() {
    let (app, _state) = common::setup_test_app().await;

    let req = Request::builder()
        .uri("/api/admin/posters")
        .body(Body::empty())
        .unwrap();

    let res = app.oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn list_posters_returns_empty() {
    let (app, _state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;

    let req = Request::builder()
        .uri("/api/admin/posters?page=1&page_size=10")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();

    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let body = res.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();

    assert_eq!(json["items"].as_array().unwrap().len(), 0);
    assert_eq!(json["total"], 0);
    assert_eq!(json["page"], 1);
    assert_eq!(json["page_size"], 10);
}

#[tokio::test]
async fn list_posters_default_pagination() {
    let (app, _state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;

    let req = Request::builder()
        .uri("/api/admin/posters")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();

    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let body = res.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();

    assert_eq!(json["page"], 1);
    assert_eq!(json["page_size"], 50);
}

#[tokio::test]
async fn list_page_too_large_for_an_offset_is_empty() {
    let (app, _state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;

    for page_size in [1, 50, 100] {
        let req = Request::builder()
            .uri(format!("/api/admin/posters?page={}&page_size={page_size}", u64::MAX))
            .header("authorization", format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();

        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);

        let body = res.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["items"].as_array().unwrap().len(), 0);
    }
}

#[tokio::test]
async fn stats_reflects_api_key_count() {
    let (app, _state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;

    // Create an API key
    let req = Request::builder()
        .method("POST")
        .uri("/api/keys")
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::from(
            serde_json::json!({"name": "test-key"}).to_string(),
        ))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // Check stats
    let req = Request::builder()
        .uri("/api/admin/stats")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let body = res.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();

    assert_eq!(json["total_api_keys"], 1);
}

#[tokio::test]
async fn poster_image_requires_auth() {
    let (app, _state) = common::setup_test_app().await;

    let req = Request::builder()
        .uri("/api/admin/posters/imdb/tt0111161/image")
        .body(Body::empty())
        .unwrap();

    let res = app.oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

// --- Global settings endpoints ---

#[tokio::test]
async fn settings_requires_auth() {
    let (app, _state) = common::setup_test_app().await;

    let req = Request::builder()
        .uri("/api/admin/settings")
        .body(Body::empty())
        .unwrap();
    let res = app.oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn get_settings_returns_defaults() {
    let (app, _state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;

    let req = Request::builder()
        .uri("/api/admin/settings")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let res = app.oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let body = res.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["image_source"], "t");
    assert_eq!(json["lang"], "en");
    assert_eq!(json["textless"], false);
    assert_eq!(json["fanart_available"], true);
    assert_eq!(json["ratings_limit"], 3);
    assert_eq!(json["ratings_order"], "mal,imdb,lb,rt,mc,rta,tmdb,trakt,mdblist,ebert");
}

#[tokio::test]
async fn update_settings_and_read_back() {
    let (app, _state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;

    // Update
    let req = Request::builder()
        .method("PUT")
        .uri("/api/admin/settings")
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::from(
            serde_json::json!({
                "image_source": "f",
                "lang": "de",
                "textless": true
            })
            .to_string(),
        ))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // Read back
    let req = Request::builder()
        .uri("/api/admin/settings")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let res = app.oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let body = res.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["image_source"], "f");
    assert_eq!(json["lang"], "de");
    assert_eq!(json["textless"], true);
}

#[tokio::test]
async fn update_settings_rejects_invalid_source() {
    let (app, _state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;

    let req = Request::builder()
        .method("PUT")
        .uri("/api/admin/settings")
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::from(
            serde_json::json!({
                "image_source": "invalid",
                "lang": "en"
            })
            .to_string(),
        ))
        .unwrap();
    let res = app.oneshot(req).await.unwrap();
    // Invalid enum values are rejected at deserialization (422), not validation (400)
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn update_settings_rejects_invalid_lang() {
    let (app, _state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;

    let req = Request::builder()
        .method("PUT")
        .uri("/api/admin/settings")
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::from(
            serde_json::json!({
                "image_source": "f",
                "lang": "../../etc"
            })
            .to_string(),
        ))
        .unwrap();
    let res = app.oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn update_settings_with_ratings_and_read_back() {
    let (app, _state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;

    let req = Request::builder()
        .method("PUT")
        .uri("/api/admin/settings")
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::from(
            serde_json::json!({
                "image_source": "t",
                "ratings_limit": 3,
                "ratings_order": "mal,imdb,rta"
            })
            .to_string(),
        ))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let req = Request::builder()
        .uri("/api/admin/settings")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let res = app.oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let body = res.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["ratings_limit"], 3);
    assert_eq!(json["ratings_order"], "mal,imdb,rta");
}

#[tokio::test]
async fn update_settings_rejects_invalid_ratings_limit() {
    let (app, _state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;

    let req = Request::builder()
        .method("PUT")
        .uri("/api/admin/settings")
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::from(
            serde_json::json!({
                "image_source": "t",
                "ratings_limit": 11
            })
            .to_string(),
        ))
        .unwrap();
    let res = app.oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}

// --- Fetch poster endpoint ---

#[tokio::test]
async fn fetch_poster_requires_auth() {
    let (app, _state) = common::setup_test_app().await;

    let req = Request::builder()
        .method("POST")
        .uri("/api/admin/posters/imdb/tt0111161/fetch")
        .body(Body::empty())
        .unwrap();

    let res = app.oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn fetch_poster_rejects_invalid_id_type() {
    let (app, _state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;

    let req = Request::builder()
        .method("POST")
        .uri("/api/admin/posters/invalid/tt0111161/fetch")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();

    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn fetch_poster_accepts_valid_id_types() {
    let (app, _state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;

    // These will fail at the generation stage (no real TMDB key) but should not
    // be rejected at the id_type validation stage (i.e. not 400).
    // tmdb requires a "movie-" or "series-" prefix on the id value.
    for (id_type, id_value) in &[("imdb", "tt0012345"), ("tmdb", "movie-12345"), ("tvdb", "12345")] {
        let req = Request::builder()
            .method("POST")
            .uri(format!("/api/admin/posters/{id_type}/{id_value}/fetch"))
            .header("authorization", format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();

        let res = app.clone().oneshot(req).await.unwrap();
        assert_ne!(
            res.status(),
            StatusCode::BAD_REQUEST,
            "id_type {id_type} should not be rejected as invalid"
        );
    }
}

#[tokio::test]
async fn update_settings_rejects_invalid_ratings_order() {
    let (app, _state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;

    let req = Request::builder()
        .method("PUT")
        .uri("/api/admin/settings")
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::from(
            serde_json::json!({
                "image_source": "t",
                "ratings_order": "imdb,bogus"
            })
            .to_string(),
        ))
        .unwrap();
    let res = app.oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}

// --- Logo admin endpoints ---

#[tokio::test]
async fn list_logos_requires_auth() {
    let (app, _state) = common::setup_test_app().await;

    let req = Request::builder()
        .uri("/api/admin/logos")
        .body(Body::empty())
        .unwrap();

    let res = app.oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn list_logos_returns_empty() {
    let (app, _state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;

    let req = Request::builder()
        .uri("/api/admin/logos?page=1&page_size=10")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();

    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let body = res.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();

    assert_eq!(json["items"].as_array().unwrap().len(), 0);
    assert_eq!(json["total"], 0);
    assert_eq!(json["page"], 1);
    assert_eq!(json["page_size"], 10);
}

#[tokio::test]
async fn logo_image_requires_auth() {
    let (app, _state) = common::setup_test_app().await;

    let req = Request::builder()
        .uri("/api/admin/logos/imdb/tt0111161")
        .body(Body::empty())
        .unwrap();

    let res = app.oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn fetch_logo_requires_auth() {
    let (app, _state) = common::setup_test_app().await;

    let req = Request::builder()
        .method("POST")
        .uri("/api/admin/logos/imdb/tt0111161/fetch")
        .body(Body::empty())
        .unwrap();

    let res = app.oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn fetch_logo_rejects_invalid_id_type() {
    let (app, _state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;

    let req = Request::builder()
        .method("POST")
        .uri("/api/admin/logos/invalid/tt0111161/fetch")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();

    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}

// --- Backdrop admin endpoints ---

#[tokio::test]
async fn list_backdrops_requires_auth() {
    let (app, _state) = common::setup_test_app().await;

    let req = Request::builder()
        .uri("/api/admin/backdrops")
        .body(Body::empty())
        .unwrap();

    let res = app.oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn list_backdrops_returns_empty() {
    let (app, _state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;

    let req = Request::builder()
        .uri("/api/admin/backdrops?page=1&page_size=10")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();

    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let body = res.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();

    assert_eq!(json["items"].as_array().unwrap().len(), 0);
    assert_eq!(json["total"], 0);
    assert_eq!(json["page"], 1);
    assert_eq!(json["page_size"], 10);
}

#[tokio::test]
async fn backdrop_image_requires_auth() {
    let (app, _state) = common::setup_test_app().await;

    let req = Request::builder()
        .uri("/api/admin/backdrops/imdb/tt0111161")
        .body(Body::empty())
        .unwrap();

    let res = app.oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn fetch_backdrop_requires_auth() {
    let (app, _state) = common::setup_test_app().await;

    let req = Request::builder()
        .method("POST")
        .uri("/api/admin/backdrops/imdb/tt0111161/fetch")
        .body(Body::empty())
        .unwrap();

    let res = app.oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn fetch_backdrop_rejects_invalid_id_type() {
    let (app, _state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;

    let req = Request::builder()
        .method("POST")
        .uri("/api/admin/backdrops/invalid/tt0111161/fetch")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();

    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn get_settings_returns_new_field_defaults() {
    let (app, _state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;

    let req = Request::builder()
        .uri("/api/admin/settings")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let res = app.oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let body = res.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["poster_position"], "bc");
    assert_eq!(json["logo_ratings_limit"], 5);
    assert_eq!(json["backdrop_ratings_limit"], 5);
    assert_eq!(json["poster_badge_style"], "d");
    assert_eq!(json["logo_badge_style"], "v");
    assert_eq!(json["backdrop_badge_style"], "v");
}

#[tokio::test]
async fn update_settings_with_poster_position_and_read_back() {
    let (app, _state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;

    let req = Request::builder()
        .method("PUT")
        .uri("/api/admin/settings")
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::from(
            serde_json::json!({
                "image_source": "t",
                "poster_position": "l",
                "logo_ratings_limit": 5,
                "backdrop_ratings_limit": 2
            })
            .to_string(),
        ))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let req = Request::builder()
        .uri("/api/admin/settings")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let res = app.oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let body = res.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["poster_position"], "l");
    assert_eq!(json["logo_ratings_limit"], 5);
    assert_eq!(json["backdrop_ratings_limit"], 2);
}

#[tokio::test]
async fn update_settings_rejects_invalid_poster_position() {
    let (app, _state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;

    let req = Request::builder()
        .method("PUT")
        .uri("/api/admin/settings")
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::from(
            serde_json::json!({
                "image_source": "t",
                "poster_position": "invalid"
            })
            .to_string(),
        ))
        .unwrap();
    let res = app.oneshot(req).await.unwrap();
    // Invalid enum values are rejected at deserialization (422), not validation (400)
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

// --- Cache purge endpoints ---

#[tokio::test]
async fn purge_endpoints_require_auth() {
    let (app, _state) = common::setup_test_app().await;

    let cases = [
        ("POST", "/api/admin/cache/purge"),
        ("DELETE", "/api/admin/posters"),
        ("DELETE", "/api/admin/logos"),
        ("DELETE", "/api/admin/backdrops"),
        ("DELETE", "/api/admin/episodes"),
        ("DELETE", "/api/admin/posters/imdb/tt0111161"),
        ("DELETE", "/api/admin/logos/imdb/tt0111161"),
        ("DELETE", "/api/admin/backdrops/imdb/tt0111161"),
        ("DELETE", "/api/admin/episodes/imdb/tt0111161"),
    ];

    for (method, uri) in cases {
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .body(Body::empty())
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "{method} {uri} should require auth");
    }
}

#[tokio::test]
async fn purge_poster_rejects_invalid_id_type() {
    let (app, _state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;

    let req = Request::builder()
        .method("DELETE")
        .uri("/api/admin/posters/invalid/tt0111161")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn purge_poster_clears_all_layers_and_spares_siblings() {
    use openposterdb_api::cache::{self, ImageType, MemCacheEntry};
    use openposterdb_api::entity::{available_ratings, image_meta};
    use sea_orm::EntityTrait;
    use std::time::Instant;

    let cache_dir = std::env::temp_dir()
        .join(format!("opdb-purge-title-test-{}", std::process::id()))
        .to_string_lossy()
        .to_string();
    let _ = std::fs::remove_dir_all(&cache_dir);

    let (app, state) = common::setup_test_app_with_options(common::TestAppOptions {
        cache_dir_override: Some(cache_dir.clone()),
        ..Default::default()
    })
    .await;
    let token = common::setup_admin(&app).await;

    let target_key = "imdb/tt123@imc";
    let sibling_key = "imdb/tt1234567@imc"; // longer id — must NOT be captured
    let logo_key = "imdb/tt123_l_t_en@i"; // same title, different kind — must survive

    // Disk: two posters + a logo.
    for value in ["tt123@imc", "tt1234567@imc"] {
        let p = cache::typed_cache_path(&cache_dir, ImageType::Poster, "imdb", value).unwrap();
        cache::write(&p, b"x").await.unwrap();
    }
    let logo_path = cache::typed_cache_path(&cache_dir, ImageType::Logo, "imdb", "tt123_l_t_en@i").unwrap();
    cache::write(&logo_path, b"x").await.unwrap();

    // SQLite image_meta + available_ratings.
    cache::upsert_meta_db(&state.db, target_key, None, ImageType::Poster).await.unwrap();
    cache::upsert_meta_db(&state.db, sibling_key, None, ImageType::Poster).await.unwrap();
    cache::upsert_meta_db(&state.db, logo_key, None, ImageType::Logo).await.unwrap();
    cache::upsert_available_ratings(&state.db, "imdb/tt123", "imc", None).await.unwrap();

    // In-memory render cache.
    state
        .image_mem_cache
        .insert(target_key.to_string(), MemCacheEntry { bytes: vec![0u8; 4].into(), release_date: None, last_checked: Instant::now(), address_known: Default::default() })
        .await;
    state
        .image_mem_cache
        .insert(sibling_key.to_string(), MemCacheEntry { bytes: vec![0u8; 4].into(), release_date: None, last_checked: Instant::now(), address_known: Default::default() })
        .await;
    state.image_mem_cache.run_pending_tasks().await;

    // In-flight render-result cache (request coalescing) — must be evicted too,
    // or a request within its 30s TTL would re-serve the stale bytes.
    state.image_inflight.insert(target_key.to_string(), vec![0u8; 4].into()).await;
    state.image_inflight.insert(sibling_key.to_string(), vec![0u8; 4].into()).await;
    state.image_inflight.run_pending_tasks().await;

    // Purge the target title's posters.
    let req = Request::builder()
        .method("DELETE")
        .uri("/api/admin/posters/imdb/tt123")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = res.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["files_deleted"], 1);
    assert_eq!(json["meta_deleted"], 1);
    assert_eq!(json["ratings_deleted"], 1);
    assert_eq!(json["external_cache_only"], false);

    // Disk: target removed; sibling + logo intact.
    assert!(!std::path::Path::new(&cache_dir).join("posters/imdb/tt123@imc.jpg").exists());
    assert!(std::path::Path::new(&cache_dir).join("posters/imdb/tt1234567@imc.jpg").exists());
    assert!(std::path::Path::new(&cache_dir).join("logos/imdb/tt123_l_t_en@i.png").exists());

    // DB: target row gone; sibling + logo remain; ratings row gone.
    assert!(image_meta::Entity::find_by_id(target_key).one(&state.db).await.unwrap().is_none());
    assert!(image_meta::Entity::find_by_id(sibling_key).one(&state.db).await.unwrap().is_some());
    assert!(image_meta::Entity::find_by_id(logo_key).one(&state.db).await.unwrap().is_some());
    assert!(available_ratings::Entity::find_by_id("imdb/tt123").one(&state.db).await.unwrap().is_none());

    // In-memory: target evicted, sibling retained — in both render and in-flight caches.
    state.image_mem_cache.run_pending_tasks().await;
    state.image_inflight.run_pending_tasks().await;
    assert!(state.image_mem_cache.get(target_key).await.is_none());
    assert!(state.image_mem_cache.get(sibling_key).await.is_some());
    assert!(state.image_inflight.get(target_key).await.is_none());
    assert!(state.image_inflight.get(sibling_key).await.is_some());

    let _ = std::fs::remove_dir_all(&cache_dir);
}

/// Files are found through their rows; one without a row goes in the background sweep.
#[tokio::test]
async fn purge_title_removes_files_without_a_row_in_the_background() {
    use openposterdb_api::cache::{self, ImageType, MemCacheEntry};
    use openposterdb_api::entity::image_meta;
    use sea_orm::{EntityTrait, Set};
    use std::time::{Duration, Instant};

    let dir = tempfile::tempdir().unwrap();
    let cache_dir = dir.path().to_string_lossy().to_string();
    let (app, state) = common::setup_test_app_with_options(common::TestAppOptions {
        cache_dir_override: Some(cache_dir.clone()),
        ..Default::default()
    })
    .await;
    let token = common::setup_admin(&app).await;

    let path = |value: &str| cache::typed_cache_path(&cache_dir, ImageType::Poster, "imdb", value).unwrap();
    for value in ["tt1@i.zm", "tt1@legacy", "tt1_t_de@orphan", "tt2@orphan", "tt12@orphan", "tt3@orphan"] {
        cache::write(&path(value), b"old").await.unwrap();
        let hour_ago = std::time::SystemTime::now() - Duration::from_secs(3600);
        std::fs::File::options().write(true).open(path(value)).unwrap().set_modified(hour_ago).unwrap();
    }
    cache::upsert_meta_db(&state.db, "imdb/tt1@i.zm", None, ImageType::Poster).await.unwrap();
    // From before the `image_type` column, whose default matches no kind.
    image_meta::Entity::insert(image_meta::ActiveModel {
        cache_key: Set("imdb/tt1@legacy".into()),
        release_date: Set(None),
        image_type: Set("poster".into()),
        created_at: Set(1),
        updated_at: Set(1),
        ..Default::default()
    })
    .exec(&state.db)
    .await
    .unwrap();

    let purge = async |title: &str| {
        let req = Request::builder()
            .method("DELETE")
            .uri(format!("/api/admin/posters/imdb/{title}"))
            .header("authorization", format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let body = res.into_body().collect().await.unwrap().to_bytes();
        serde_json::from_slice::<serde_json::Value>(&body).unwrap()
    };
    let json = purge("tt1").await;
    assert_eq!(json["files_deleted"], 2);
    assert_eq!(json["meta_deleted"], 1);
    assert!(!path("tt1@i.zm").exists());
    assert!(!path("tt1@legacy").exists());
    purge("tt2").await; // joins the sweep already scheduled

    // Before the sweep, a leftover gets into memory and the purged one is rendered again.
    let orphan_key = "imdb/tt1_t_de@orphan";
    let entry = MemCacheEntry { bytes: vec![0u8; 4].into(), release_date: None, last_checked: Instant::now(), address_known: Default::default() };
    state.image_mem_cache.insert(orphan_key.into(), entry).await;
    state.title_sweeps.write(&path("tt1@i.zm"), "new".into()).await.unwrap();

    let deadline = Instant::now() + Duration::from_secs(20);
    while path("tt1_t_de@orphan").exists() || path("tt2@orphan").exists() || state.image_mem_cache.contains_key(orphan_key) {
        assert!(Instant::now() < deadline, "leftover files were not swept");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(path("tt1@i.zm").exists(), "rendered after the purge");
    assert!(path("tt12@orphan").exists(), "another title");
    assert!(path("tt3@orphan").exists(), "not purged");

    // A purge after the sweep has ended starts a new one.
    purge("tt3").await;
    let deadline = Instant::now() + Duration::from_secs(20);
    while path("tt3@orphan").exists() {
        assert!(Instant::now() < deadline, "leftover file was not swept");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn purge_all_clears_disk_db_and_memory() {
    use openposterdb_api::cache::{self, ImageType, MemCacheEntry};
    use openposterdb_api::services::db;
    use std::time::Instant;

    let cache_dir = std::env::temp_dir()
        .join(format!("opdb-purge-all-test-{}", std::process::id()))
        .to_string_lossy()
        .to_string();
    let _ = std::fs::remove_dir_all(&cache_dir);

    let (app, state) = common::setup_test_app_with_options(common::TestAppOptions {
        cache_dir_override: Some(cache_dir.clone()),
        ..Default::default()
    })
    .await;
    let token = common::setup_admin(&app).await;

    let poster_path = cache::typed_cache_path(&cache_dir, ImageType::Poster, "imdb", "tt1@i").unwrap();
    cache::write(&poster_path, b"x").await.unwrap();
    cache::upsert_meta_db(&state.db, "imdb/tt1@i", None, ImageType::Poster).await.unwrap();
    cache::upsert_meta_db(&state.db, "imdb/tt2_l@i", None, ImageType::Logo).await.unwrap();
    cache::upsert_available_ratings(&state.db, "imdb/tt1", "i", None).await.unwrap();
    state
        .image_mem_cache
        .insert("imdb/tt1@i".to_string(), MemCacheEntry { bytes: vec![0u8; 4].into(), release_date: None, last_checked: Instant::now(), address_known: Default::default() })
        .await;
    state.image_mem_cache.run_pending_tasks().await;
    state.fanart_negative.insert("imdb/tt1_f_en_neg".to_string(), ()).await;
    state.fanart_failed.insert("imdb/tt1_f_err".to_string(), ()).await;

    let req = Request::builder()
        .method("POST")
        .uri("/api/admin/cache/purge")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    // Both fanart negative caches go too, so fanart is re-attempted right away.
    assert!(state.fanart_negative.get("imdb/tt1_f_en_neg").await.is_none());
    assert!(state.fanart_failed.get("imdb/tt1_f_err").await.is_none());
    let body = res.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["meta_deleted"], 2);
    assert_eq!(json["ratings_deleted"], 1);
    assert_eq!(json["external_cache_only"], false);
    assert_eq!(json["dirs_cleared"], 1); // only posters/ existed

    assert_eq!(db::count_image_meta_by_kind(&state.db).await.unwrap().total, 0);
    assert!(!std::path::Path::new(&cache_dir).join("posters").exists());

    state.image_mem_cache.run_pending_tasks().await;
    assert!(state.image_mem_cache.get("imdb/tt1@i").await.is_none());

    let _ = std::fs::remove_dir_all(&cache_dir);
}

#[tokio::test]
async fn purge_title_external_cache_only_clears_db_without_disk() {
    use openposterdb_api::cache::{self, ImageType};
    use openposterdb_api::entity::image_meta;
    use sea_orm::EntityTrait;

    let cache_dir = std::env::temp_dir()
        .join(format!("opdb-purge-eco-test-{}", std::process::id()))
        .to_string_lossy()
        .to_string();
    let _ = std::fs::remove_dir_all(&cache_dir);

    let (app, state) = common::setup_test_app_with_options(common::TestAppOptions {
        external_cache_only: true,
        cache_dir_override: Some(cache_dir.clone()),
        ..Default::default()
    })
    .await;
    let token = common::setup_admin(&app).await;

    cache::upsert_meta_db(&state.db, "imdb/tt9@i", None, ImageType::Poster).await.unwrap();

    let req = Request::builder()
        .method("DELETE")
        .uri("/api/admin/posters/imdb/tt9")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = res.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["external_cache_only"], true);
    assert_eq!(json["files_deleted"], 0);
    assert_eq!(json["meta_deleted"], 1);

    assert!(image_meta::Entity::find_by_id("imdb/tt9@i").one(&state.db).await.unwrap().is_none());
    // No cache directory is ever created under EXTERNAL_CACHE_ONLY.
    assert!(!std::path::Path::new(&cache_dir).exists());
}

#[tokio::test]
async fn purge_poster_variant_clears_only_that_key() {
    use openposterdb_api::cache::{self, ImageType, MemCacheEntry};
    use openposterdb_api::entity::{available_ratings, image_meta};
    use sea_orm::EntityTrait;
    use std::time::Instant;

    let cache_dir = std::env::temp_dir()
        .join(format!("opdb-purge-variant-test-{}", std::process::id()))
        .to_string_lossy()
        .to_string();
    let _ = std::fs::remove_dir_all(&cache_dir);

    let (app, state) = common::setup_test_app_with_options(common::TestAppOptions {
        cache_dir_override: Some(cache_dir.clone()),
        ..Default::default()
    })
    .await;
    let token = common::setup_admin(&app).await;

    let target_key = "imdb/tt0111161_t_de@imc";
    let sibling_key = "imdb/tt0111161@imc"; // same title, different variant — must survive

    for value in ["tt0111161_t_de@imc", "tt0111161@imc"] {
        let p = cache::typed_cache_path(&cache_dir, ImageType::Poster, "imdb", value).unwrap();
        cache::write(&p, b"x").await.unwrap();
    }
    cache::upsert_meta_db(&state.db, target_key, None, ImageType::Poster).await.unwrap();
    cache::upsert_meta_db(&state.db, sibling_key, None, ImageType::Poster).await.unwrap();
    cache::upsert_available_ratings(&state.db, "imdb/tt0111161", "imc", None).await.unwrap();
    state
        .image_mem_cache
        .insert(target_key.to_string(), MemCacheEntry { bytes: vec![0u8; 4].into(), release_date: None, last_checked: Instant::now(), address_known: Default::default() })
        .await;
    state
        .image_mem_cache
        .insert(sibling_key.to_string(), MemCacheEntry { bytes: vec![0u8; 4].into(), release_date: None, last_checked: Instant::now(), address_known: Default::default() })
        .await;
    state.image_mem_cache.run_pending_tasks().await;
    state.image_inflight.insert(target_key.to_string(), vec![0u8; 4].into()).await;
    state.image_inflight.insert(sibling_key.to_string(), vec![0u8; 4].into()).await;
    state.image_inflight.run_pending_tasks().await;

    // Purge ONLY the target variant (?scope=variant; cache value '@' percent-encoded).
    let req = Request::builder()
        .method("DELETE")
        .uri("/api/admin/posters/imdb/tt0111161_t_de%40imc?scope=variant")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = res.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["files_deleted"], 1);
    assert_eq!(json["meta_deleted"], 1);
    // A single-variant purge leaves the title's shared available_ratings index alone.
    assert_eq!(json["ratings_deleted"], 0);

    // Disk + DB: only the target variant is gone; the sibling variant survives.
    assert!(!std::path::Path::new(&cache_dir).join("posters/imdb/tt0111161_t_de@imc.jpg").exists());
    assert!(std::path::Path::new(&cache_dir).join("posters/imdb/tt0111161@imc.jpg").exists());
    assert!(image_meta::Entity::find_by_id(target_key).one(&state.db).await.unwrap().is_none());
    assert!(image_meta::Entity::find_by_id(sibling_key).one(&state.db).await.unwrap().is_some());
    assert!(available_ratings::Entity::find_by_id("imdb/tt0111161").one(&state.db).await.unwrap().is_some());

    // In-memory: only the target variant evicted, in both render and in-flight caches.
    state.image_mem_cache.run_pending_tasks().await;
    state.image_inflight.run_pending_tasks().await;
    assert!(state.image_mem_cache.get(target_key).await.is_none());
    assert!(state.image_mem_cache.get(sibling_key).await.is_some());
    assert!(state.image_inflight.get(target_key).await.is_none());
    assert!(state.image_inflight.get(sibling_key).await.is_some());

    let _ = std::fs::remove_dir_all(&cache_dir);
}

#[tokio::test]
async fn clear_all_stages_aside_then_background_removes_and_sweeps() {
    use openposterdb_api::cache;

    let cache_dir = std::env::temp_dir()
        .join(format!("opdb-stage-test-{}", std::process::id()))
        .to_string_lossy()
        .to_string();
    let _ = std::fs::remove_dir_all(&cache_dir);

    // Seed three cache subdirs (incl. the preview thumbnails) with files; leave the rest absent.
    for sub in ["posters", "base", "preview"] {
        std::fs::create_dir_all(format!("{cache_dir}/{sub}/imdb")).unwrap();
        std::fs::write(format!("{cache_dir}/{sub}/imdb/x.jpg"), b"x").unwrap();
    }

    // Staging renames the existing subdirs aside instantly (rename, not delete).
    let staged = cache::stage_cache_for_clear(&cache_dir).await.unwrap();
    assert_eq!(staged.len(), 3);
    assert!(!std::path::Path::new(&cache_dir).join("posters").exists());
    assert!(!std::path::Path::new(&cache_dir).join("base").exists());
    assert!(!std::path::Path::new(&cache_dir).join("preview").exists());
    for p in &staged {
        assert!(p.exists());
        assert!(p.file_name().unwrap().to_str().unwrap().starts_with(".purging."));
    }

    // Background removal clears the staged dirs entirely.
    cache::remove_staged_dirs(staged).await;
    let leftovers: Vec<_> = std::fs::read_dir(&cache_dir).unwrap().filter_map(|e| e.ok()).collect();
    assert!(leftovers.is_empty(), "staged dirs should be gone after removal");

    // Startup sweep removes a leftover staged dir but spares a real cache subdir.
    std::fs::create_dir_all(format!("{cache_dir}/.purging.posters.123-0/imdb")).unwrap();
    std::fs::create_dir_all(format!("{cache_dir}/posters/imdb")).unwrap();
    cache::cleanup_staged_dirs(&cache_dir).await.unwrap();
    assert!(!std::path::Path::new(&cache_dir).join(".purging.posters.123-0").exists());
    assert!(std::path::Path::new(&cache_dir).join("posters").exists());

    let _ = std::fs::remove_dir_all(&cache_dir);
}

#[tokio::test]
async fn purge_all_external_cache_only_skips_disk() {
    use openposterdb_api::cache::{self, ImageType};

    let cache_dir = std::env::temp_dir()
        .join(format!("opdb-purge-all-eco-{}", std::process::id()))
        .to_string_lossy()
        .to_string();
    let _ = std::fs::remove_dir_all(&cache_dir);

    let (app, state) = common::setup_test_app_with_options(common::TestAppOptions {
        external_cache_only: true,
        cache_dir_override: Some(cache_dir.clone()),
        ..Default::default()
    })
    .await;
    let token = common::setup_admin(&app).await;

    cache::upsert_meta_db(&state.db, "imdb/tt1@i", None, ImageType::Poster).await.unwrap();

    let req = Request::builder()
        .method("POST")
        .uri("/api/admin/cache/purge")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = res.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["external_cache_only"], true);
    assert_eq!(json["dirs_cleared"], 0); // disk staging skipped under EXTERNAL_CACHE_ONLY
    assert_eq!(json["meta_deleted"], 1);

    // DB is still cleared; no cache directory is ever created.
    assert_eq!(openposterdb_api::services::db::count_image_meta_by_kind(&state.db).await.unwrap().total, 0);
    assert!(!std::path::Path::new(&cache_dir).exists());
}

#[tokio::test]
async fn purge_title_evicts_every_id_cache_variant() {
    use openposterdb_api::id::{self, IdType, MediaType, ResolvePreference, ResolvedId};

    let cache_dir = std::env::temp_dir()
        .join(format!("opdb-purge-idcache-test-{}", std::process::id()))
        .to_string_lossy()
        .to_string();
    let _ = std::fs::remove_dir_all(&cache_dir);

    let (app, state) = common::setup_test_app_with_options(common::TestAppOptions {
        cache_dir_override: Some(cache_dir.clone()),
        ..Default::default()
    })
    .await;
    let token = common::setup_admin(&app).await;

    let resolved = ResolvedId {
        imdb_id: None,
        tmdb_id: 1,
        tvdb_id: None,
        media_type: MediaType::Tv,
        poster_path: None,
        release_date: None,
        episode: None,
    };
    // A bare TVDB id is cached once per resolve preference.
    let keys: Vec<String> = ResolvePreference::ALL
        .iter()
        .map(|&p| id::id_cache_key(IdType::Tvdb, "79168", p))
        .collect();
    assert_eq!(keys.len(), 2);
    assert_ne!(keys[0], keys[1]);
    for key in &keys {
        state.id_cache.insert(key.clone(), resolved.clone()).await;
    }
    let other = id::id_cache_key(IdType::Tvdb, "791680", ResolvePreference::Series);
    state.id_cache.insert(other.clone(), resolved.clone()).await;

    let req = Request::builder()
        .method("DELETE")
        .uri("/api/admin/posters/tvdb/79168")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    for key in &keys {
        assert!(state.id_cache.get(key).await.is_none(), "{key} should be purged");
    }
    assert!(state.id_cache.get(&other).await.is_some());

    let _ = std::fs::remove_dir_all(&cache_dir);
}

#[tokio::test]
async fn clear_posters_removes_only_posters() {
    use openposterdb_api::cache::{self, ImageType};
    use openposterdb_api::entity::image_meta;
    use sea_orm::EntityTrait;

    let cache_dir = std::env::temp_dir()
        .join(format!("opdb-clear-kind-test-{}", std::process::id()))
        .to_string_lossy()
        .to_string();
    let _ = std::fs::remove_dir_all(&cache_dir);

    let (app, state) = common::setup_test_app_with_options(common::TestAppOptions {
        cache_dir_override: Some(cache_dir.clone()),
        ..Default::default()
    })
    .await;
    let token = common::setup_admin(&app).await;

    // Two posters + one logo, on disk and in image_meta.
    for v in ["tt1@i", "tt2@i"] {
        let p = cache::typed_cache_path(&cache_dir, ImageType::Poster, "imdb", v).unwrap();
        cache::write(&p, b"x").await.unwrap();
        cache::upsert_meta_db(&state.db, &format!("imdb/{v}"), None, ImageType::Poster).await.unwrap();
    }
    let logo_path = cache::typed_cache_path(&cache_dir, ImageType::Logo, "imdb", "tt1_l@i").unwrap();
    cache::write(&logo_path, b"x").await.unwrap();
    cache::upsert_meta_db(&state.db, "imdb/tt1_l@i", None, ImageType::Logo).await.unwrap();

    let req = Request::builder()
        .method("DELETE")
        .uri("/api/admin/posters")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = res.into_body().collect().await.unwrap().to_bytes();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["dir_cleared"], true);
    assert_eq!(json["meta_deleted"], 2);

    // The posters dir is staged aside (gone); the logo dir + rows are untouched.
    assert!(!std::path::Path::new(&cache_dir).join("posters").exists());
    assert!(std::path::Path::new(&cache_dir).join("logos/imdb/tt1_l@i.png").exists());
    assert!(image_meta::Entity::find_by_id("imdb/tt1@i").one(&state.db).await.unwrap().is_none());
    assert!(image_meta::Entity::find_by_id("imdb/tt2@i").one(&state.db).await.unwrap().is_none());
    assert!(image_meta::Entity::find_by_id("imdb/tt1_l@i").one(&state.db).await.unwrap().is_some());

    let _ = std::fs::remove_dir_all(&cache_dir);
}

// --- List filters, sorting and thumbnails ---

async fn get(app: &axum::Router, token: &str, uri: &str) -> axum::response::Response {
    let req = Request::builder()
        .uri(uri)
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    app.clone().oneshot(req).await.unwrap()
}

async fn get_json(app: &axum::Router, token: &str, uri: &str) -> serde_json::Value {
    let res = get(app, token, uri).await;
    assert_eq!(res.status(), StatusCode::OK, "{uri}");
    let body = res.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&body).unwrap()
}

/// The listed cache keys, in order, and the reported total.
async fn list_keys(app: &axum::Router, token: &str, uri: &str) -> (Vec<String>, u64) {
    let json = get_json(app, token, uri).await;
    let keys = json["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["cache_key"].as_str().unwrap().to_string())
        .collect();
    (keys, json["total"].as_u64().unwrap())
}

const DAY: i64 = 86_400;
const MOVIE: &str = "imdb/tt0111161@mil.pbc.sh.li.dd.bm.shr.bgd.zm";
const MOVIE_LARGE: &str = "imdb/tt0111161_t_de@mil.pbc.sh.li.dd.bl.shr.bgd.zl";
const SERIES: &str = "tmdb/series-1396_f_fallback@.pbc.sh.li.dd.bm.shr.bgd.zvl";
const TVDB: &str = "tvdb/81189@i.pbc.sh.li.dd.bm.shr.bgd.x1.zm";
/// Orphan from before image sizes were part of the key.
const LEGACY: &str = "imdb/tt0000001@il";

/// Seed posters with known timestamps (created and updated deliberately disagree).
async fn seed_posters(state: &openposterdb_api::AppState) {
    use openposterdb_api::entity::image_meta;
    use sea_orm::{EntityTrait, Set};

    let now = chrono::Utc::now().timestamp();
    let rows = [
        // key, release date, created (days ago), updated (days ago)
        (MOVIE, Some("1994-09-23"), 50, 0),
        (MOVIE_LARGE, None, 40, 40),
        (SERIES, Some("2008-01-20"), 30, 3),
        (TVDB, Some(""), 20, 20),
        (LEGACY, Some("1950-01-01"), 100, 100),
    ];
    for (key, release_date, created, updated) in rows {
        image_meta::Entity::insert(image_meta::ActiveModel {
            cache_key: Set(key.into()),
            release_date: Set(release_date.map(Into::into)),
            image_type: Set("p".into()),
            created_at: Set(now - created * DAY),
            // A minute inside the day boundary, so the clock can tick mid-test.
            updated_at: Set(now - updated * DAY + 60),
            ..Default::default()
        })
        .exec(&state.db)
        .await
        .unwrap();
    }
}

#[tokio::test]
async fn list_without_filters_is_newest_created_first() {
    let (app, state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;
    seed_posters(&state).await;

    let all = vec![TVDB, SERIES, MOVIE_LARGE, MOVIE, LEGACY];
    for uri in ["/api/admin/posters", "/api/admin/posters?sort=created&order=desc", "/api/admin/posters?q=", "/api/admin/posters?q=%20"] {
        let (keys, total) = list_keys(&app, &token, uri).await;
        assert_eq!(keys, all, "{uri}");
        assert_eq!(total, 5, "{uri}");
    }
}

#[tokio::test]
async fn list_filters_alone_and_combined() {
    let (app, state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;
    seed_posters(&state).await;

    let cases: &[(&str, &[&str])] = &[
        // q: any part of the id, any case.
        ("q=tt0111161", &[MOVIE_LARGE, MOVIE]),
        ("q=0111", &[MOVIE_LARGE, MOVIE]),
        ("q=TT0111161", &[MOVIE_LARGE, MOVIE]),
        ("q=Series-13", &[SERIES]),
        ("q=%2081189%20", &[TVDB]),
        // ...but never the id type, variant or settings suffix.
        ("q=imdb", &[]),
        ("q=imdb/tt", &[]),
        ("q=tvdb", &[]),
        ("q=fallback", &[]),
        ("q=pbc", &[]),
        ("q=mil", &[]),
        ("q=zm", &[]),
        ("q=@", &[]),
        // Wildcards are literal.
        ("q=%25", &[]),
        ("q=_", &[]),
        ("q=tt%25161", &[]),
        ("q=tt011116_", &[]),
        ("q=%5C", &[]),
        ("q='", &[]),
        ("id_type=imdb", &[MOVIE_LARGE, MOVIE, LEGACY]),
        ("id_type=tmdb", &[SERIES]),
        ("id_type=tvdb", &[TVDB]),
        // Badge size `.bl` is not image size `.zl`, `.zl` is not `.zvl`, and a
        // key without a size matches none.
        ("size=small", &[]),
        ("size=medium", &[TVDB, MOVIE]),
        ("size=large", &[MOVIE_LARGE]),
        ("size=very-large", &[SERIES]),
        ("updated_within=1", &[MOVIE]),
        ("updated_within=7", &[SERIES, MOVIE]),
        ("updated_within=30", &[TVDB, SERIES, MOVIE]),
        ("updated_within=90", &[TVDB, SERIES, MOVIE_LARGE, MOVIE]),
        ("q=tt0&id_type=imdb&size=medium&updated_within=7", &[MOVIE]),
        ("q=tt0&id_type=tmdb", &[]),
        ("q=1&updated_within=30&sort=updated&order=asc", &[TVDB, SERIES, MOVIE]),
    ];
    for (query, expected) in cases {
        let (keys, total) = list_keys(&app, &token, &format!("/api/admin/posters?{query}")).await;
        assert_eq!(&keys, expected, "{query}");
        assert_eq!(total, expected.len() as u64, "{query}");
    }

    // Filters stay within the requested kind.
    let (keys, total) = list_keys(&app, &token, "/api/admin/logos?q=tt0111161").await;
    assert!(keys.is_empty());
    assert_eq!(total, 0);
}

#[tokio::test]
async fn list_total_counts_filtered_set_across_pages() {
    let (app, state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;
    seed_posters(&state).await;

    let base = "/api/admin/posters?id_type=imdb&page_size=2";
    let (first, total) = list_keys(&app, &token, base).await;
    assert_eq!(first, [MOVIE_LARGE, MOVIE]);
    assert_eq!(total, 3);
    let (second, total) = list_keys(&app, &token, &format!("{base}&page=2")).await;
    assert_eq!(second, [LEGACY]);
    assert_eq!(total, 3);
}

#[tokio::test]
async fn list_sorts_both_ways() {
    let (app, state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;
    seed_posters(&state).await;

    let cases: &[(&str, &[&str])] = &[
        ("sort=created&order=asc", &[LEGACY, MOVIE, MOVIE_LARGE, SERIES, TVDB]),
        ("sort=updated", &[MOVIE, SERIES, TVDB, MOVIE_LARGE, LEGACY]),
        ("sort=updated&order=asc", &[LEGACY, MOVIE_LARGE, TVDB, SERIES, MOVIE]),
        ("sort=created&q=1&updated_within=30", &[TVDB, SERIES, MOVIE]),
        ("sort=updated&page_size=2&page=3", &[LEGACY]),
        ("sort=updated&page_size=2&page=4", &[]),
    ];
    for (query, expected) in cases {
        let (keys, _) = list_keys(&app, &token, &format!("/api/admin/posters?{query}")).await;
        assert_eq!(&keys, expected, "{query}");
    }
}

#[tokio::test]
async fn list_size_filter_matches_real_keys_of_every_kind() {
    use openposterdb_api::cache::{self, ImageType};
    use openposterdb_api::image::serve::settings_cache_suffix;
    use openposterdb_api::services::db::{ImageSize, RenderSettings};

    let (app, state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;

    let sizes = [
        (None, "medium"), // the default
        (Some(ImageSize::Small), "small"),
        (Some(ImageSize::Large), "large"),
        (Some(ImageSize::VeryLarge), "very-large"),
    ];
    // Defaults, and every optional segment that can sit next to the size.
    let mut decorated = RenderSettings::default();
    decorated.poster_badge_split = true;
    decorated.episode_blur = true;
    decorated.backdrop_edge_inset_x = 5;
    decorated.backdrop_edge_inset_y = 5;

    for kind in [ImageType::Poster, ImageType::Logo, ImageType::Backdrop, ImageType::Episode] {
        for (i, settings) in [RenderSettings::default(), decorated.clone()].iter().enumerate() {
            for (size, name) in sizes {
                let key = format!("imdb/tt{i}{name}{}{}", kind.kind_prefix(), settings_cache_suffix(settings, kind, size));
                cache::upsert_meta_db(&state.db, &key, None, kind).await.unwrap();
            }
        }
        for (_, name) in sizes {
            let (keys, total) = list_keys(&app, &token, &format!("/api/admin/{}?size={name}", kind.subdir())).await;
            assert_eq!(total, 2, "{kind:?} {name}");
            assert!(keys.iter().all(|k| k.contains(&format!("{name}{}@", kind.kind_prefix()))), "{kind:?} {name}: {keys:?}");
        }
    }
}

#[tokio::test]
async fn list_rejects_bad_filter_values() {
    let (app, _state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;

    let long = "a".repeat(65);
    for query in [
        "id_type=anidb",
        "id_type=",
        "size=huge",
        "size=.zm",
        "updated_within=2",
        "updated_within=0",
        "updated_within=-1",
        "updated_within=week",
        "sort=name",
        "sort=created_at",
        "sort=release_date",
        "order=up",
        &format!("q={long}"),
    ] {
        for kind in ["posters", "logos", "backdrops", "episodes"] {
            let res = get(&app, &token, &format!("/api/admin/{kind}?{query}")).await;
            assert_eq!(res.status(), StatusCode::BAD_REQUEST, "{kind}?{query}");
        }
    }
    let res = get(&app, &token, &format!("/api/admin/posters?q={}", &long[..64])).await;
    assert_eq!(res.status(), StatusCode::OK);
}

#[tokio::test]
async fn stats_counts_images_per_kind() {
    use openposterdb_api::cache::{self, ImageType};

    let (app, state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;
    for (kind, n) in [(ImageType::Poster, 4), (ImageType::Logo, 3), (ImageType::Backdrop, 2), (ImageType::Episode, 1)] {
        for i in 0..n {
            let key = format!("imdb/tt{i}{}@.zm", kind.kind_prefix());
            cache::upsert_meta_db(&state.db, &key, None, kind).await.unwrap();
        }
    }

    let json = get_json(&app, &token, "/api/admin/stats").await;
    assert_eq!(json["total_images"], 10);
    assert_eq!(json["total_posters"], 4);
    assert_eq!(json["total_logos"], 3);
    assert_eq!(json["total_backdrops"], 2);
    assert_eq!(json["total_episodes"], 1);
}

/// Admin URI serving the cached image of `kind` stored under `imdb/{value}`.
fn image_uri(kind: openposterdb_api::cache::ImageType, value: &str) -> String {
    use openposterdb_api::cache::ImageType;
    let tail = match kind {
        ImageType::Poster | ImageType::Episode => "/image",
        ImageType::Logo | ImageType::Backdrop => "",
    };
    format!("/api/admin/{}/imdb/{value}{tail}", kind.subdir())
}

/// Encode a solid-colour image in the format `kind` is cached in. The left half
/// of a logo is fully transparent.
fn encoded_image(kind: openposterdb_api::cache::ImageType, w: u32, h: u32) -> Vec<u8> {
    use image::{DynamicImage, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
    use openposterdb_api::cache::ImageType;

    let mut buf = std::io::Cursor::new(Vec::new());
    match kind {
        ImageType::Logo => {
            let img = RgbaImage::from_fn(w, h, |x, _| {
                if x < w / 2 { Rgba([0, 0, 0, 0]) } else { Rgba([255, 255, 255, 255]) }
            });
            DynamicImage::ImageRgba8(img).write_to(&mut buf, ImageFormat::Png).unwrap();
        }
        _ => {
            let img = RgbImage::from_pixel(w, h, Rgb([200, 30, 30]));
            DynamicImage::ImageRgb8(img).write_to(&mut buf, ImageFormat::Jpeg).unwrap();
        }
    }
    buf.into_inner()
}

#[tokio::test]
async fn thumb_shrinks_each_kind_and_leaves_the_cache_alone() {
    use openposterdb_api::cache::{self, ImageType};

    let dir = tempfile::tempdir().unwrap();
    let cache_dir = dir.path().to_string_lossy().to_string();
    let (app, _state) = common::setup_test_app_with_options(common::TestAppOptions {
        cache_dir_override: Some(cache_dir.clone()),
        ..Default::default()
    })
    .await;
    let token = common::setup_admin(&app).await;

    for (kind, w, h, thumb_h) in [
        (ImageType::Poster, 580, 870, 540),
        (ImageType::Logo, 780, 260, 120),
        (ImageType::Backdrop, 1920, 1080, 203), // 202.5, rounded
        (ImageType::Episode, 780, 439, 203),
    ] {
        let original = encoded_image(kind, w, h);
        let path = cache::typed_cache_path(&cache_dir, kind, "imdb", "tt1@i.zm").unwrap();
        cache::write(&path, &original).await.unwrap();
        let uri = image_uri(kind, "tt1@i.zm");

        // Full image: unchanged, with or without an explicit thumb=false.
        for uri in [uri.clone(), format!("{uri}?thumb=false")] {
            let res = get(&app, &token, &uri).await;
            assert_eq!(res.status(), StatusCode::OK);
            assert!(res.headers().get("cache-control").is_none());
            assert_eq!(res.into_body().collect().await.unwrap().to_bytes(), original);
        }

        let res = get(&app, &token, &format!("{uri}?thumb=true")).await;
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers()["content-type"], kind.content_type());
        assert_eq!(res.headers()["cache-control"], "private, no-cache");
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let format = image::guess_format(&bytes).unwrap();
        assert_eq!(format.to_mime_type(), kind.content_type());
        let thumb = image::load_from_memory(&bytes).unwrap();
        assert_eq!((thumb.width(), thumb.height()), (360, thumb_h), "{kind:?}");

        if kind == ImageType::Logo {
            assert!(thumb.color().has_alpha());
            let thumb = thumb.to_rgba8();
            assert_eq!(thumb.get_pixel(10, 60)[3], 0);
            assert_eq!(thumb.get_pixel(350, 60).0, [255, 255, 255, 255]);
            // White on transparent stays white at the edge: no dark fringe.
            for p in thumb.pixels().filter(|p| p[3] > 0) {
                assert!(p[0] >= 250, "fringe pixel {p:?}");
            }
        }

        // Nothing extra was written next to the cached file.
        let files = std::fs::read_dir(path.parent().unwrap()).unwrap().count();
        assert_eq!(files, 1);
    }
    let subdirs = std::fs::read_dir(dir.path()).unwrap().count();
    assert_eq!(subdirs, 4);
}

#[tokio::test]
async fn thumb_never_upscales() {
    use openposterdb_api::cache::{self, ImageType};

    let dir = tempfile::tempdir().unwrap();
    let cache_dir = dir.path().to_string_lossy().to_string();
    let (app, _state) = common::setup_test_app_with_options(common::TestAppOptions {
        cache_dir_override: Some(cache_dir.clone()),
        ..Default::default()
    })
    .await;
    let token = common::setup_admin(&app).await;

    for (w, h) in [(120, 180), (360, 540)] {
        let original = encoded_image(ImageType::Poster, w, h);
        let path = cache::typed_cache_path(&cache_dir, ImageType::Poster, "imdb", "tt1@i.zm").unwrap();
        cache::write(&path, &original).await.unwrap();
        let res = get(&app, &token, "/api/admin/posters/imdb/tt1@i.zm/image?thumb=true").await;
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.into_body().collect().await.unwrap().to_bytes(), original);
    }
}

#[tokio::test]
async fn thumb_errors_match_the_full_image_endpoint() {
    use openposterdb_api::cache::{self, ImageType};

    let dir = tempfile::tempdir().unwrap();
    let cache_dir = dir.path().to_string_lossy().to_string();
    let (app, _state) = common::setup_test_app_with_options(common::TestAppOptions {
        cache_dir_override: Some(cache_dir.clone()),
        ..Default::default()
    })
    .await;
    let token = common::setup_admin(&app).await;

    async fn parts(res: axum::response::Response) -> (StatusCode, String) {
        let status = res.status();
        let body = res.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8(body.to_vec()).unwrap())
    }

    for kind in [ImageType::Poster, ImageType::Logo, ImageType::Backdrop, ImageType::Episode] {
        let uri = image_uri(kind, "tt1@i.zm");
        let thumb_uri = format!("{uri}?thumb=true");

        // No session.
        let req = Request::builder().uri(&thumb_uri).body(Body::empty()).unwrap();
        assert_eq!(app.clone().oneshot(req).await.unwrap().status(), StatusCode::UNAUTHORIZED);

        // Missing file, unknown id type, path traversal: same answer as the full image.
        let missing = parts(get(&app, &token, &uri).await).await;
        assert_eq!(missing.0, StatusCode::NOT_FOUND);
        assert_eq!(parts(get(&app, &token, &thumb_uri).await).await, missing);
        for bad in [uri.replace("imdb", "anidb"), uri.replace("tt1@i.zm", "..%2Ftt1")] {
            let full = parts(get(&app, &token, &bad).await).await;
            assert_eq!(full.0, StatusCode::BAD_REQUEST, "{bad}");
            assert_eq!(parts(get(&app, &token, &format!("{bad}?thumb=true")).await).await, full);
        }

        // Undecodable files (garbage, empty, truncated) answer like a missing one.
        let path = cache::typed_cache_path(&cache_dir, kind, "imdb", "tt1@i.zm").unwrap();
        let mut truncated = encoded_image(kind, 780, 439);
        truncated.truncate(40);
        for corrupt in [b"not an image".to_vec(), Vec::new(), truncated] {
            cache::write(&path, &corrupt).await.unwrap();
            assert_eq!(parts(get(&app, &token, &thumb_uri).await).await, missing, "{kind:?}");
        }
    }
}
