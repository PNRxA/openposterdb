//! `PATCH` on the three settings routes: only the fields sent change, also when
//! several requests arrive together.

mod common;

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::TestAppOptions;
use http_body_util::BodyExt;
use openposterdb_api::services::db;
use openposterdb_api::{build_app, AppState};
use sea_orm::{ConnectionTrait, SqlxSqliteConnector};
use serde_json::{json, Value};
use tower::ServiceExt;

const GLOBAL: &str = "/api/admin/settings";
const OWN: &str = "/api/key/me/settings";

async fn send(app: &axum::Router, method: &str, uri: &str, token: &str, body: Value) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    if !token.is_empty() {
        req = req.header("authorization", format!("Bearer {token}"));
    }
    let body = if method == "GET" || method == "DELETE" { Body::empty() } else { Body::from(body.to_string()) };
    let res = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

struct Setup {
    app: axum::Router,
    state: Arc<AppState>,
    admin: String,
    key_id: i32,
    raw_key: String,
    session: String,
    _dir: Option<tempfile::TempDir>,
}

impl Setup {
    async fn new(app: axum::Router, state: Arc<AppState>) -> Self {
        let admin = common::setup_admin(&app).await;
        let (_, key) = send(&app, "POST", "/api/keys", &admin, json!({"name": "k"})).await;
        let raw_key = key["key"].as_str().unwrap().to_string();
        let (_, login) = send(&app, "POST", "/api/auth/key-login", "", json!({"api_key": raw_key})).await;
        Setup {
            app,
            state,
            admin,
            key_id: key["id"].as_i64().unwrap() as i32,
            raw_key,
            session: login["token"].as_str().unwrap().to_string(),
            _dir: None,
        }
    }

    async fn in_memory() -> Self {
        let (app, state) = common::setup_test_app().await;
        Self::new(app, state).await
    }

    /// On disk with several connections, so that requests really run side by side.
    async fn on_disk() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = SqlxSqliteConnector::from_sqlx_sqlite_pool(common::file_backed_pool(&dir).await);
        let (_, state) = common::setup_test_app().await;
        let state = Arc::new(AppState { db, ..(*state).clone() });
        Setup { _dir: Some(dir), ..Self::new(build_app(state.clone()), state).await }
    }

    fn key_uri(&self) -> String {
        format!("/api/keys/{}/settings", self.key_id)
    }

    /// Every settings route with a token for it. The global one comes last, as a
    /// change there shows in a key without settings of its own.
    fn routes(&self) -> [(String, String); 3] {
        [
            (self.key_uri(), self.admin.clone()),
            (OWN.into(), self.session.clone()),
            (GLOBAL.into(), self.admin.clone()),
        ]
    }

    async fn get(&self, uri: &str, token: &str) -> Value {
        let (status, body) = send(&self.app, "GET", uri, token, Value::Null).await;
        assert_eq!(status, StatusCode::OK);
        body
    }

    async fn patch(&self, uri: &str, token: &str, body: Value) -> Value {
        let (status, saved) = send(&self.app, "PATCH", uri, token, body.clone()).await;
        assert_eq!(status, StatusCode::OK, "{uri} {body}: {saved}");
        saved
    }
}

/// `settings` with a different, valid value for every field that can be changed.
fn all_changed(settings: &Value) -> Value {
    let mut changed = serde_json::Map::new();
    for (key, value) in settings.as_object().unwrap() {
        let other = match (key.as_str(), value) {
            ("fanart_available" | "is_default" | "free_api_key_locked", _) => continue,
            ("image_source", _) => json!("f"),
            ("lang", _) => json!("de"),
            ("ratings_order", _) => json!("rt,imdb"),
            ("ratings_exclude", _) => json!("mal"),
            ("poster_fit", _) => json!("blur"),
            (_, Value::Bool(b)) => json!(!b),
            (_, Value::Number(n)) => json!(n.as_i64().unwrap() + 4),
            (k, _) if k.ends_with("_position") => json!("l"),
            (k, _) if k.ends_with("_badge_style") => json!("h"),
            (k, _) if k.ends_with("_label_style") => json!("t"),
            (k, v) if k.ends_with("_badge_direction") => json!(if v == "v" { "h" } else { "v" }),
            (k, _) if k.ends_with("_size") => json!("xs"),
            (k, _) if k.ends_with("_badge_shape") => json!("p"),
            (k, _) if k.ends_with("_badge_background") => json!("n"),
            (k, _) => panic!("give {k} a value here"),
        };
        assert_ne!(&other, value, "{key}");
        changed.insert(key.clone(), other);
    }
    Value::Object(changed)
}

fn with(settings: &Value, changes: &Value) -> Value {
    let mut all = settings.clone();
    all.as_object_mut().unwrap().extend(changes.as_object().unwrap().clone());
    all
}

#[tokio::test]
async fn changes_every_field_on_its_own_and_keeps_the_others() {
    let s = Setup::in_memory().await;
    for (uri, token) in s.routes() {
        let mut expected = s.get(&uri, &token).await;
        for (field, value) in all_changed(&expected).as_object().unwrap() {
            let mut change = json!({ field: value });
            let saved = s.patch(&uri, &token, change.clone()).await;
            if uri != GLOBAL {
                change["is_default"] = json!(false);
            }
            expected = with(&expected, &change);
            assert_eq!(saved, expected, "{uri} {field}");
        }
        assert_eq!(s.get(&uri, &token).await, expected);
        // The key follows the global settings again.
        send(&s.app, "DELETE", &s.key_uri(), &s.admin, Value::Null).await;
    }
}

#[tokio::test]
async fn concurrent_changes_of_different_fields_all_survive() {
    let s = Setup::on_disk().await;
    for (uri, token) in s.routes() {
        let changes = all_changed(&s.get(&uri, &token).await);
        let requests = changes.as_object().unwrap().iter().map(|(field, value)| {
            let (app, uri, token, body) = (s.app.clone(), uri.clone(), token.clone(), json!({ field: value }));
            tokio::spawn(async move { send(&app, "PATCH", &uri, &token, body).await })
        });
        for request in requests.collect::<Vec<_>>() {
            let (status, body) = request.await.unwrap();
            assert_eq!(status, StatusCode::OK, "{body}");
        }
        let saved = s.get(&uri, &token).await;
        assert_eq!(with(&saved, &changes), saved, "{uri}");
        send(&s.app, "DELETE", &s.key_uri(), &s.admin, Value::Null).await;
    }
}

#[tokio::test]
async fn refuses_what_it_cannot_save_and_changes_nothing() {
    let s = Setup::in_memory().await;
    for (uri, token) in s.routes() {
        s.patch(&uri, &token, json!({"lang": "de"})).await;
        let before = s.get(&uri, &token).await;
        for (body, message) in [
            (json!({"textless": true, "ratings_limit": 11}), "ratings_limit must be between"),
            (json!({"textless": true, "lang": "x"}), "lang must be"),
            (json!({"textless": true, "ratings_order": "imdb,imdb"}), "duplicate"),
            (json!({"textless": true, "ratings_exclude": "nope"}), "unknown rating source"),
            (json!({"textless": true, "poster_position": "zz"}), "position"),
            (json!({"textless": true, "ratings_limit": "3"}), "invalid type"),
            (json!({"textless": true, "poster_positon": "l"}), "'poster_positon' is not"),
            (json!({"textless": true, "fanart_available": false}), "'fanart_available' is not"),
            (json!({"textless": true, "is_default": true}), "'is_default' is not"),
            (json!({"textless": true, "lang": null}), "'lang' must not be null"),
            (json!({"lang": "fr", "fanart_lang": "es"}), "'lang' is given twice"),
        ] {
            let (status, answer) = send(&s.app, "PATCH", &uri, &token, body.clone()).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{uri} {body}");
            assert!(answer["error"].as_str().unwrap().contains(message), "{body}: {answer}");
        }
        for body in [json!([]), json!("lang"), json!(null)] {
            let (status, _) = send(&s.app, "PATCH", &uri, &token, body).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        }
        assert_eq!(s.get(&uri, &token).await, before);
    }
    // Only the global settings have these.
    for field in ["free_api_key_enabled", "free_api_key_locked"] {
        let (status, _) = send(&s.app, "PATCH", OWN, &s.session, json!({ field: true })).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{field}");
    }
    let (status, _) = send(&s.app, "PATCH", GLOBAL, &s.admin, json!({"free_api_key_locked": true})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = send(&s.app, "PATCH", GLOBAL, &s.admin, json!({"free_api_key_enabled": null})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn takes_the_older_field_names_like_put() {
    let s = Setup::in_memory().await;
    for (uri, token) in s.routes() {
        let old = json!({"poster_source": "f", "fanart_lang": "de", "fanart_textless": true});
        let saved = s.patch(&uri, &token, old).await;
        assert_eq!(saved, with(&saved, &json!({"image_source": "f", "lang": "de", "textless": true})));
    }
}

#[tokio::test]
async fn an_edge_inset_is_clamped_like_put_and_returned_as_saved() {
    let s = Setup::in_memory().await;
    for (uri, token) in s.routes() {
        let saved = s.patch(&uri, &token, json!({"backdrop_edge_inset_x": 99})).await;
        assert_eq!(saved["backdrop_edge_inset_x"], 50);
        assert_eq!(s.get(&uri, &token).await, saved);
    }
}

#[tokio::test]
async fn an_empty_change_saves_nothing() {
    let s = Setup::in_memory().await;
    for (uri, token) in s.routes() {
        let before = s.get(&uri, &token).await;
        assert_eq!(s.patch(&uri, &token, json!({})).await, before);
    }
    assert!(db::get_global_settings(&s.state.db).await.unwrap().is_empty());
    assert!(db::get_api_key_settings(&s.state.db, s.key_id).await.unwrap().is_none());
}

#[tokio::test]
async fn a_key_without_settings_gets_a_copy_of_the_global_ones() {
    let s = Setup::in_memory().await;
    for (uri, token) in &s.routes()[..2] {
        s.patch(GLOBAL, &s.admin, json!({"lang": "de", "ratings_limit": 7, "poster_fit": "pad"})).await;
        let saved = s.patch(uri, token, json!({"textless": true})).await;
        let expected = json!({
            "lang": "de", "ratings_limit": 7, "poster_fit": "pad", "textless": true, "is_default": false,
        });
        assert_eq!(saved, with(&saved, &expected));

        // It is a copy: the global settings no longer reach the key.
        s.patch(GLOBAL, &s.admin, json!({"lang": "fr"})).await;
        assert_eq!(s.get(uri, token).await, saved);
        send(&s.app, "DELETE", uri, token, Value::Null).await;
    }
}

#[tokio::test]
async fn a_deleted_key_is_a_clean_error() {
    let s = Setup::in_memory().await;
    send(&s.app, "DELETE", &format!("/api/keys/{}", s.key_id), &s.admin, Value::Null).await;
    for body in [json!({"lang": "de"}), json!({})] {
        let (status, _) = send(&s.app, "PATCH", &s.key_uri(), &s.admin, body.clone()).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = send(&s.app, "PATCH", OWN, &s.session, body).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    assert!(db::get_api_key_settings(&s.state.db, s.key_id).await.unwrap().is_none());
}

#[tokio::test]
async fn a_reset_or_deletion_at_the_same_moment_leaves_one_or_the_other() {
    let s = Setup::on_disk().await;
    let put = json!({"image_source": "t", "lang": "de", "ratings_limit": 7});
    for _ in 0..20 {
        send(&s.app, "PUT", OWN, &s.session, put.clone()).await;
        let change = json!({"textless": true});
        let (patched, reset) = tokio::join!(
            send(&s.app, "PATCH", OWN, &s.session, change),
            send(&s.app, "DELETE", OWN, &s.session, Value::Null),
        );
        assert_eq!((patched.0, reset.0), (StatusCode::OK, StatusCode::OK));
        let now = s.get(OWN, &s.session).await;
        let expected = if now["is_default"] == true { json!({"textless": false}) } else { json!({"textless": true}) };
        assert_eq!(now, with(&now, &with(&expected, &json!({"lang": "en", "ratings_limit": 3}))));
    }

    let key_uri = format!("/api/keys/{}", s.key_id);
    let (patched, deleted) = tokio::join!(
        send(&s.app, "PATCH", OWN, &s.session, json!({"textless": true})),
        send(&s.app, "DELETE", &key_uri, &s.admin, Value::Null),
    );
    assert!([StatusCode::OK, StatusCode::UNAUTHORIZED].contains(&patched.0), "{}", patched.0);
    assert_eq!(deleted.0, StatusCode::OK);
    assert!(db::get_api_key_settings(&s.state.db, s.key_id).await.unwrap().is_none());
}

// --- Free API key ---

#[tokio::test]
async fn the_free_key_and_the_other_settings_do_not_touch_each_other() {
    let s = Setup::in_memory().await;
    s.patch(GLOBAL, &s.admin, json!({"lang": "de"})).await;
    assert!(!s.state.is_free_api_key_enabled().await);

    let saved = s.patch(GLOBAL, &s.admin, json!({"free_api_key_enabled": true})).await;
    assert_eq!(saved, with(&saved, &json!({"lang": "de", "free_api_key_enabled": true})));
    assert!(s.state.is_free_api_key_enabled().await, "the old value is still cached");

    let saved = s.patch(GLOBAL, &s.admin, json!({"textless": true})).await;
    assert_eq!(saved["free_api_key_enabled"], true);
}

#[tokio::test]
async fn a_free_key_fixed_by_the_config_is_not_saved() {
    let opts = TestAppOptions { free_key_enabled: Some(false), ..Default::default() };
    let (app, state) = common::setup_test_app_with_options(opts).await;
    let s = Setup::new(app, state).await;
    let saved = s.patch(GLOBAL, &s.admin, json!({"free_api_key_enabled": true, "lang": "de"})).await;
    let expected = json!({"free_api_key_enabled": false, "free_api_key_locked": true, "lang": "de"});
    assert_eq!(saved, with(&saved, &expected));
    assert!(!db::get_global_settings(&s.state.db).await.unwrap().contains_key("free_api_key_enabled"));
}

// --- Caches ---

/// Serve a request with the key, which caches its settings and the global ones.
async fn use_key(s: &Setup) {
    let (status, _) = send(&s.app, "GET", &format!("/{}/isValid", s.raw_key), "", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
}

async fn cached_lang(s: &Setup) -> Option<String> {
    s.state.settings_cache.get(&s.key_id).await.map(|c| c.lang.to_string())
}

#[tokio::test]
async fn a_change_is_served_even_if_the_old_values_were_cached_while_it_was_saved() {
    let s = Setup::on_disk().await;
    for ((uri, token), lang) in s.routes().into_iter().zip(["de", "fr", "es"]) {
        if uri == GLOBAL {
            send(&s.app, "DELETE", OWN, &s.session, Value::Null).await;
        }
        use_key(&s).await;
        let old = cached_lang(&s).await;

        // Holds the change up until a reader has cached the old values once more.
        let lock = db::begin_write(&s.state.db).await.unwrap();
        lock.execute_unprepared("INSERT INTO global_settings VALUES ('k', 'v') ON CONFLICT DO NOTHING").await.unwrap();
        let app = s.app.clone();
        let change = tokio::spawn(async move { send(&app, "PATCH", &uri, &token, json!({"lang": lang})).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        s.state.settings_cache.invalidate_all();
        s.state.global_settings_cache.invalidate(&()).await;
        use_key(&s).await;
        assert_eq!(cached_lang(&s).await, old);
        lock.commit().await.unwrap();

        assert_eq!(change.await.unwrap().0, StatusCode::OK);
        use_key(&s).await;
        assert_eq!(cached_lang(&s).await.as_deref(), Some(lang));
    }
}

#[tokio::test]
async fn the_settings_page_reads_what_is_saved_and_not_a_cached_copy() {
    let s = Setup::in_memory().await;
    use_key(&s).await;
    db::set_global_settings_batch(&s.state.db, &[("lang", "de"), ("free_api_key_enabled", "true")]).await.unwrap();
    let now = s.get(GLOBAL, &s.admin).await;
    assert_eq!(now, with(&now, &json!({"lang": "de", "free_api_key_enabled": true})));
}

// --- PUT and access ---

#[tokio::test]
async fn put_still_resets_what_is_left_out() {
    let s = Setup::in_memory().await;
    for (uri, token) in s.routes() {
        s.patch(&uri, &token, json!({"lang": "de", "ratings_limit": 7})).await;
        let (status, body) = send(&s.app, "PUT", &uri, &token, json!({"image_source": "f"})).await;
        assert_eq!((status, body), (StatusCode::OK, json!({"ok": true})));
        let now = s.get(&uri, &token).await;
        assert_eq!(now, with(&now, &json!({"image_source": "f", "lang": "en", "ratings_limit": 3})));
        // It still ignores what it does not know, but needs the image source.
        let (status, _) = send(&s.app, "PUT", &uri, &token, json!({"image_source": "t", "other": null})).await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) = send(&s.app, "PUT", &uri, &token, json!({"lang": "de"})).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    }
}

#[tokio::test]
async fn needs_the_same_login_as_put() {
    let s = Setup::in_memory().await;
    for (uri, token) in s.routes() {
        let wrong = if token == s.admin { &s.session } else { &s.admin };
        for method in ["PUT", "PATCH"] {
            for bad in ["", "junk", wrong] {
                let (status, _) = send(&s.app, method, &uri, bad, json!({"image_source": "f"})).await;
                assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {uri} {bad}");
            }
        }
        assert_eq!(s.get(&uri, &token).await["image_source"], "t");
    }
}

#[tokio::test]
async fn cors_allows_patch() {
    let (app, _) = common::setup_test_app_with_cors(Some("https://example.com".into())).await;
    let req = Request::builder()
        .method("OPTIONS")
        .uri(GLOBAL)
        .header("origin", "https://example.com")
        .header("access-control-request-method", "PATCH")
        .body(Body::empty())
        .unwrap();
    let res = app.oneshot(req).await.unwrap();
    let methods = res.headers()["access-control-allow-methods"].to_str().unwrap();
    assert!(methods.split(',').any(|m| m == "PATCH"), "{methods}");
}
