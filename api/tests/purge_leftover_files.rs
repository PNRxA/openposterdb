//! A purged title's files without an `image_meta` row are removed in the
//! background. Until that has happened, none of them may be served.
//!
//! ID resolution and the TMDB base poster are pre-seeded, so nothing here uses
//! the network.

mod common;

use std::time::{Duration, Instant, SystemTime};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use openposterdb_api::cache;
use openposterdb_api::entity::image_meta;
use openposterdb_api::id::{MediaType, ResolvedId};
use openposterdb_api::image::serve;
use openposterdb_api::services::db::{ImageSize, RenderSettings};
use sea_orm::EntityTrait;
use tower::ServiceExt;

const ID: &str = "tt7777777";
const OLD: &[u8] = b"the old image";

#[tokio::test]
async fn request_right_after_a_purge_renders_a_leftover_file_anew() {
    // Also one written just before the purge, whose row was not in the database yet.
    for age in [Duration::ZERO, Duration::from_secs(3600)] {
        let dir = tempfile::tempdir().unwrap();
        let cache_dir = dir.path().to_string_lossy().to_string();
        let (app, state) = common::setup_test_app_with_options(common::TestAppOptions {
            cache_dir_override: Some(cache_dir.clone()),
            disable_fanart: true,
            ..Default::default()
        })
        .await;
        let token = common::setup_admin(&app).await;

        let base = cache::base_poster_path(&cache_dir, "/base.jpg", ImageSize::Medium.tmdb_size()).unwrap();
        let mut jpeg = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(200, 300).write_to(&mut jpeg, image::ImageFormat::Jpeg).unwrap();
        cache::write(&base, &jpeg.into_inner()).await.unwrap();

        let render = async || {
            let resolved = ResolvedId {
                imdb_id: Some(ID.into()),
                tmdb_id: 777_777,
                tvdb_id: None,
                media_type: MediaType::Movie,
                poster_path: Some("/base.jpg".into()),
                release_date: Some("2000-01-01".into()),
                episode: None,
            };
            state.id_cache.insert(format!("imdb/{ID}"), resolved).await;
            // No ratings, so that no provider is asked.
            let settings = RenderSettings { ratings_limit: 0, ..RenderSettings::default() };
            serve::handle_inner(&state, "imdb", ID, settings, None).await.unwrap().bytes
        };
        let admin = async |method: &str, path: &str| {
            let req = Request::builder()
                .method(method)
                .uri(format!("/api/admin/posters/imdb/{path}"))
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap();
            let res = app.clone().oneshot(req).await.unwrap();
            (res.status(), res.into_body().collect().await.unwrap().to_bytes())
        };

        // Render once to learn the key, then turn the file into an old leftover.
        render().await;
        let row = image_meta::Entity::find().all(&state.db).await.unwrap();
        let key = row.iter().find(|row| row.cache_key.starts_with("imdb/")).unwrap().cache_key.clone();
        let value = key.strip_prefix("imdb/").unwrap();
        let path = cache::typed_cache_path(&cache_dir, cache::ImageType::Poster, "imdb", value).unwrap();
        let orphan = path.with_file_name(format!("{ID}_t_de@orphan.jpg"));
        for path in [&path, &orphan] {
            std::fs::write(path, OLD).unwrap();
            std::fs::File::options().write(true).open(path).unwrap().set_modified(SystemTime::now() - age).unwrap();
        }
        image_meta::Entity::delete_by_id(&key).exec(&state.db).await.unwrap();
        state.image_mem_cache.invalidate_all();
        state.image_inflight.invalidate_all();
        assert_eq!(render().await, OLD, "the leftover is in use");

        assert_eq!(admin("DELETE", ID).await.0, StatusCode::OK);
        assert_eq!(admin("GET", &format!("{value}/image")).await.0, StatusCode::NOT_FOUND);
        assert!(path.exists(), "the sweep has not run yet");
        let new = render().await;
        assert_ne!(new, OLD);
        assert_eq!(std::fs::read(&path).unwrap(), new);
        assert_eq!(admin("GET", &format!("{value}/image")).await, (StatusCode::OK, new.clone()));

        let deadline = Instant::now() + Duration::from_secs(20);
        while orphan.exists() {
            assert!(Instant::now() < deadline, "leftover file was not swept");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(std::fs::read(&path).unwrap(), new, "the sweep spares the new render");
        assert!(image_meta::Entity::find_by_id(&key).one(&state.db).await.unwrap().is_some());
        state.image_mem_cache.invalidate_all();
        assert_eq!(render().await, new);
    }
}
