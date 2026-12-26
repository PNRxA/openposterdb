//! `GET /api/admin/stats/cache`: figures about the images in `image_meta` and the
//! titles in `available_ratings`.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use openposterdb_api::cache::ImageType;
use openposterdb_api::image::serve;
use openposterdb_api::services::cache_stats;
use openposterdb_api::services::db::{BadgeStyle, ImageSize, RenderSettings};
use sea_orm::{ConnectionTrait, DatabaseConnection};
use serde_json::{json, Value};
use tower::ServiceExt;

const DAY: i64 = 86_400;
/// 2026-12-24 15:20 UTC
const NOW: i64 = 1_798_125_600;
const TODAY: i64 = NOW - NOW % DAY;

async fn stats(db: &DatabaseConnection) -> Value {
    serde_json::to_value(cache_stats::compute(db, NOW).await.unwrap()).unwrap()
}

/// `variant` and size are what the settings and the request make of them.
fn key(id: &str, kind: ImageType, variant: &str, size: ImageSize) -> String {
    let settings = RenderSettings {
        poster_badge_style: BadgeStyle::Horizontal,
        logo_badge_style: BadgeStyle::Vertical,
        backdrop_badge_style: BadgeStyle::Vertical,
        episode_badge_style: BadgeStyle::Vertical,
        ..RenderSettings::default()
    };
    let suffix = serve::settings_cache_suffix_with_ratings(&settings, kind, Some(size), "@i");
    format!("{id}{variant}{suffix}")
}

async fn insert(db: &DatabaseConnection, key: &str, kind: ImageType, created_at: i64, updated_at: i64) {
    let kind = kind.db_value();
    let sql = format!(
        "INSERT INTO image_meta (cache_key, image_type, created_at, updated_at) VALUES ('{key}', '{kind}', {created_at}, {updated_at})"
    );
    db.execute_unprepared(&sql).await.unwrap();
}

#[tokio::test]
async fn an_empty_cache_is_all_zeros() {
    let (_app, state) = common::setup_test_app().await;
    let mut stats = stats(&state.db).await;
    let daily = stats.as_object_mut().unwrap().remove("daily").unwrap();
    assert_eq!(daily.as_array().unwrap().len(), 30);
    assert_eq!(daily[0], json!({"date": "2026-11-25", "first_cached": 0, "last_rendered": 0, "updated": 0}));
    assert_eq!(daily[29]["date"], "2026-12-24");
    assert_eq!(
        stats,
        json!({
            "generated_at": NOW,
            "by_kind": {"poster": 0, "logo": 0, "backdrop": 0, "episode": 0},
            "breakdowns": {"id_type": [], "image_size": [], "language": [], "badge_style": [], "image_source": []},
            "unparsed_images": 0, "top_titles": [], "decades": [], "titles_without_date": 0,
            "ratings": {"titles": 0, "sources": []},
            "api_keys": {"active_7d": 0, "active_30d": 0, "idle": 0, "never_used": 0}
        })
    );
}

#[tokio::test]
async fn images_are_broken_down_by_what_their_keys_say() {
    use ImageSize::*;
    use ImageType::*;
    let (_app, state) = common::setup_test_app().await;
    let old = TODAY - 40 * DAY;
    for (key, kind, created_at, updated_at) in [
        (key("imdb/tt1", Poster, "", Medium), Poster, TODAY, NOW),
        (key("imdb/tt1", Poster, "_t_de", Large), Poster, TODAY - 1, TODAY),
        (key("imdb/tt1", Poster, "_f_tl", Medium), Poster, old, TODAY - 1),
        (key("imdb/tt1", Poster, "_f_fallback_t_de_tl", Medium), Poster, old, old),
        (key("imdb/tt1", Logo, "_l_t_en", VeryLarge), Logo, TODAY - 29 * DAY, old),
        (key("tmdb/movie-5", Backdrop, "_b_f", Small), Backdrop, TODAY - 29 * DAY - 1, old),
        (key("tmdb/episode-5-S1E1", Episode, "", Medium), Episode, old, old),
        ("tvdb/7@old".to_string(), Poster, old, old),
    ] {
        insert(&state.db, &key, kind, created_at, updated_at).await;
    }

    let stats = stats(&state.db).await;
    assert_eq!(stats["by_kind"], json!({"poster": 5, "logo": 1, "backdrop": 1, "episode": 1}));
    assert_eq!(stats["unparsed_images"], 1);
    let counts = |name: &str| -> Value {
        let list = stats["breakdowns"][name].as_array().unwrap();
        list.iter().map(|v| json!([v["value"], v["count"]])).collect()
    };
    assert_eq!(counts("id_type"), json!([["imdb", 5], ["tmdb", 2], ["tvdb", 1]]));
    assert_eq!(counts("image_size"), json!([["medium", 4], ["large", 1], ["small", 1], ["very-large", 1]]));
    // Not the textless fanart poster, whose key has no language, nor other kinds.
    assert_eq!(counts("language"), json!([["de", 2], ["en", 2]]));
    assert_eq!(counts("badge_style"), json!([["h", 4], ["v", 3]]));
    assert_eq!(counts("image_source"), json!([["t", 4], ["f", 3]]));
    assert_eq!(
        stats["top_titles"],
        json!([
            {"id_type": "imdb", "id_value": "tt1", "variants": 5},
            {"id_type": "tmdb", "id_value": "episode-5-S1E1", "variants": 1},
            {"id_type": "tmdb", "id_value": "movie-5", "variants": 1},
            {"id_type": "tvdb", "id_value": "7", "variants": 1}
        ])
    );
    let day = |i: usize| ["first_cached", "last_rendered", "updated"].map(|field| stats["daily"][i][field].as_i64().unwrap());
    assert_eq!([day(29), day(28), day(0)], [[1, 2, 2], [1, 1, 1], [1, 0, 0]]);
    assert_eq!((1..28).map(day).max(), Some([0, 0, 0]));
}

#[tokio::test]
async fn only_images_rendered_again_count_as_updated() {
    use ImageType::*;
    let (_app, state) = common::setup_test_app().await;
    let first = TODAY - 29 * DAY;
    for (id, kind, created_at, updated_at) in [
        ("new", Poster, NOW, NOW),
        ("same-day", Poster, TODAY, NOW),
        ("older", Logo, first - DAY, NOW),
        ("new-on-first-day", Poster, first, first),
        ("updated-on-first-day", Poster, first - 1, first),
        ("too-long-ago", Poster, first - DAY, first - 1),
    ] {
        insert(&state.db, &format!("imdb/{id}@i"), kind, created_at, updated_at).await;
    }
    let stats = stats(&state.db).await;
    let day = |i: usize| ["last_rendered", "updated"].map(|field| stats["daily"][i][field].as_i64().unwrap());
    assert_eq!([day(29), day(0)], [[3, 2], [2, 1]]);
    assert_eq!((1..29).map(day).max(), Some([0, 0]));
}

/// More rows than a page holds, with many written in the same second.
#[tokio::test]
async fn every_page_is_read_once() {
    let (_app, state) = common::setup_test_app().await;
    let suffix = key("", ImageType::Poster, "", ImageSize::Medium);
    for (variant, title, updated_at) in [("", "n", "9"), ("_t_de", "n % 3", "n / 100")] {
        let sql = format!(
            "WITH RECURSIVE i(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM i WHERE n < 4500) \
             INSERT INTO image_meta (cache_key, image_type, created_at, updated_at) \
             SELECT 'imdb/tt' || ({title}) || '{variant}' || '{}' || n, 'p', 1, {updated_at} FROM i",
            if variant.is_empty() { &suffix } else { "@" },
        );
        state.db.execute_unprepared(&sql).await.unwrap();
    }
    let stats = stats(&state.db).await;
    assert_eq!(stats["by_kind"]["poster"], 9000);
    assert_eq!(stats["breakdowns"]["id_type"], json!([{"value": "imdb", "count": 9000}]));
    let top = stats["top_titles"].as_array().unwrap();
    assert_eq!(top.len(), 10);
    assert_eq!(top[..3].iter().map(|t| t["variants"].as_i64().unwrap()).collect::<Vec<_>>(), [1501, 1501, 1500]);
    assert_eq!(top[3]["variants"], 1);
}

#[tokio::test]
async fn titles_by_decade_and_rating_source() {
    let (_app, state) = common::setup_test_app().await;
    for (id, sources, date) in [
        ("tt1", "itr", "'1994-09-23'"),
        ("tt2", "it", "'1999-12-31'"),
        ("tt3", "i", "'2000-01-01'"),
        ("tt4", "", "NULL"),
        ("tt5", "a", "''"),
    ] {
        let sql = format!("INSERT INTO available_ratings (id_key, sources, updated_at, release_date) VALUES ('imdb/{id}', '{sources}', 1, {date})");
        state.db.execute_unprepared(&sql).await.unwrap();
    }
    let stats = stats(&state.db).await;
    assert_eq!(stats["decades"], json!([{"decade": 1990, "titles": 2}, {"decade": 2000, "titles": 1}]));
    assert_eq!(stats["titles_without_date"], 2);
    let sources = json!([
        {"source": "imdb", "titles": 3}, {"source": "tmdb", "titles": 2},
        {"source": "rt", "titles": 1}, {"source": "rta", "titles": 1}
    ]);
    assert_eq!(stats["ratings"], json!({"titles": 5, "sources": sources}));
}

#[tokio::test]
async fn api_keys_by_last_use() {
    let (_app, state) = common::setup_test_app().await;
    state.db.execute_unprepared("INSERT INTO admin_users (id, username, password_hash) VALUES (1, 'a', 'b')").await.unwrap();
    let ago = |secs: i64| format!("datetime({}, 'unixepoch')", NOW - secs);
    let times = [ago(0), ago(7 * DAY), ago(7 * DAY + 1), ago(30 * DAY), ago(30 * DAY + 1), "NULL".into(), "NULL".into(), "NULL".into()];
    for (i, last_used_at) in times.iter().enumerate() {
        let sql = format!("INSERT INTO api_keys (name, key_hash, key_prefix, created_by, last_used_at) VALUES ('k', '{i}', '', 1, {last_used_at})");
        state.db.execute_unprepared(&sql).await.unwrap();
    }
    let expected = json!({"active_7d": 2, "active_30d": 2, "idle": 1, "never_used": 3});
    assert_eq!(stats(&state.db).await["api_keys"], expected);
}

#[tokio::test]
async fn the_endpoint_keeps_its_result() {
    let (app, state) = common::setup_test_app().await;
    let token = common::setup_admin(&app).await;
    let get = || async {
        let req = Request::builder()
            .uri("/api/admin/stats/cache")
            .header("authorization", format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        serde_json::from_slice::<Value>(&axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap()).unwrap()
    };
    insert(&state.db, "imdb/tt1@i", ImageType::Poster, 1, 1).await;
    let (first, second) = tokio::join!(get(), get());
    assert_eq!(first["by_kind"]["poster"], 1);
    assert_eq!(first, second);
    insert(&state.db, "imdb/tt2@i", ImageType::Poster, 1, 1).await;
    assert_eq!(get().await, first);
    state.cache_stats.invalidate_all();
    assert_eq!(get().await["by_kind"]["poster"], 2);
}
