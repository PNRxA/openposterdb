use std::sync::Arc;

use axum::routing::{delete, get, post};
use axum::Router;

use crate::handlers;
use crate::AppState;

pub fn admin_routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/admin/stats", get(handlers::admin::stats))
        .route("/api/admin/stats/cache", get(handlers::stats::cache_stats))
        .route("/api/admin/stats/usage", get(handlers::stats::usage_stats))
        .route("/api/admin/stats/settings", get(handlers::stats::setting_stats))
        .route("/api/admin/cache/purge", post(handlers::admin::purge_all))
        .route("/api/admin/posters", get(handlers::admin::list_posters).delete(handlers::admin::clear_posters))
        .route("/api/admin/posters/{id_type}/{id_value}", delete(handlers::admin::purge_poster))
        .route("/api/admin/posters/{id_type}/{id_value}/image", get(handlers::admin::poster_image))
        .route("/api/admin/posters/{id_type}/{id_value}/fetch", post(handlers::admin::fetch_poster))
        .route("/api/admin/posters/{id_type}/{id_value}/render", post(handlers::admin::render_poster))
        .route("/api/admin/logos", get(handlers::admin::list_logos).delete(handlers::admin::clear_logos))
        .route("/api/admin/logos/{id_type}/{id_value}", get(handlers::admin::logo_image).delete(handlers::admin::purge_logo))
        .route("/api/admin/logos/{id_type}/{id_value}/fetch", post(handlers::admin::fetch_logo))
        .route("/api/admin/logos/{id_type}/{id_value}/render", post(handlers::admin::render_logo))
        .route("/api/admin/backdrops", get(handlers::admin::list_backdrops).delete(handlers::admin::clear_backdrops))
        .route("/api/admin/backdrops/{id_type}/{id_value}", get(handlers::admin::backdrop_image).delete(handlers::admin::purge_backdrop))
        .route("/api/admin/backdrops/{id_type}/{id_value}/fetch", post(handlers::admin::fetch_backdrop))
        .route("/api/admin/backdrops/{id_type}/{id_value}/render", post(handlers::admin::render_backdrop))
        .route("/api/admin/episodes", get(handlers::admin::list_episodes).delete(handlers::admin::clear_episodes))
        .route("/api/admin/episodes/{id_type}/{id_value}", delete(handlers::admin::purge_episode))
        .route("/api/admin/episodes/{id_type}/{id_value}/image", get(handlers::admin::episode_image))
        .route("/api/admin/episodes/{id_type}/{id_value}/fetch", post(handlers::admin::fetch_episode))
        .route("/api/admin/episodes/{id_type}/{id_value}/render", post(handlers::admin::render_episode))
        .route("/api/admin/preview/poster", get(handlers::preview::preview_poster))
        .route("/api/admin/preview/logo", get(handlers::preview::preview_logo))
        .route("/api/admin/preview/backdrop", get(handlers::preview::preview_backdrop))
        .route("/api/admin/preview/episode", get(handlers::preview::preview_episode))
        .route(
            "/api/admin/settings",
            get(handlers::admin::get_settings)
                .put(handlers::admin::update_settings)
                .patch(handlers::admin::patch_settings),
        )
}
