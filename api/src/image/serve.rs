use axum::http::header;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use sha2::{Sha256, Digest};
use std::sync::Arc;
use std::time::Instant;

use crate::cache::{self, MemCacheEntry};
use crate::error::AppError;
use crate::id::{self, IdType, MediaType, ResolvePreference, format_tmdb_id_value};
use crate::image::generate;
use crate::services::db::{BadgeAppearance, BadgeDirection, BadgePosition, BadgeSize, BadgeStyle, ImageSize, LabelStyle, RenderSettings};
use crate::services::fanart::{FanartClient, FanartImages, FanartPoster, PosterMatch};
use crate::services::lang::lang_base;
use crate::services::ratings;
use crate::AppState;

/// Threshold (ms) above which requests are logged as slow.
const SLOW_REQUEST_MS: u64 = 2000;

/// Logo or backdrop — image types served via TMDB images API (primary) with
/// fanart.tv fallback, or vice versa when the user prefers fanart.
/// Posters are excluded because they use a separate code path (`handle_inner`) with
/// staleness checks and background refresh that these endpoints don't need.
#[derive(Debug, Clone, Copy)]
pub enum LogoBackdropKind {
    Logo,
    Backdrop,
}

impl From<LogoBackdropKind> for cache::ImageType {
    fn from(k: LogoBackdropKind) -> Self {
        match k {
            LogoBackdropKind::Logo => cache::ImageType::Logo,
            LogoBackdropKind::Backdrop => cache::ImageType::Backdrop,
        }
    }
}

/// Resolved per-type render parameters for logo/backdrop generation.
///
/// For logos, `position` and `badge_direction` are hardcoded (TopRight / Vertical)
/// and not passed to `generate_logo` — only `badge_style`, `label_style`, and
/// `badge_size` are used. They exist here so backdrop callers can read them
/// without a separate code path.
struct LbRenderParams {
    position: BadgePosition,
    badge_direction: BadgeDirection,
    badge_style: BadgeStyle,
    label_style: LabelStyle,
    badge_size: BadgeSize,
    appearance: BadgeAppearance,
    /// Backdrop edge insets (percent of dimension). Zero for logos.
    edge_inset_x: i32,
    edge_inset_y: i32,
}

impl LbRenderParams {
    fn from_settings(lb_kind: LogoBackdropKind, settings: &RenderSettings) -> Self {
        let position = match lb_kind {
            LogoBackdropKind::Logo => BadgePosition::TopRight,
            LogoBackdropKind::Backdrop => settings.backdrop_position,
        };
        let badge_direction = match lb_kind {
            LogoBackdropKind::Logo => BadgeDirection::Vertical,
            LogoBackdropKind::Backdrop => settings.backdrop_badge_direction.resolve(position),
        };
        let badge_style = match lb_kind {
            LogoBackdropKind::Logo => settings.logo_badge_style,
            LogoBackdropKind::Backdrop => settings.backdrop_badge_style,
        }
        .resolve(badge_direction);
        let label_style = match lb_kind {
            LogoBackdropKind::Logo => settings.logo_label_style,
            LogoBackdropKind::Backdrop => settings.backdrop_label_style,
        };
        let badge_size = match lb_kind {
            LogoBackdropKind::Logo => settings.logo_badge_size,
            LogoBackdropKind::Backdrop => settings.backdrop_badge_size,
        };
        let appearance = match lb_kind {
            LogoBackdropKind::Logo => settings.logo_appearance(),
            LogoBackdropKind::Backdrop => settings.backdrop_appearance(),
        };
        // Edge insets are backdrop-only; logos render at a fixed anchor.
        let (edge_inset_x, edge_inset_y) = match lb_kind {
            LogoBackdropKind::Logo => (0, 0),
            LogoBackdropKind::Backdrop => (
                crate::services::db::clamp_edge_inset(settings.backdrop_edge_inset_x),
                crate::services::db::clamp_edge_inset(settings.backdrop_edge_inset_y),
            ),
        };
        Self { position, badge_direction, badge_style, label_style, badge_size, appearance, edge_inset_x, edge_inset_y }
    }
}

/// Returns a cache key suffix for badge position.
pub fn position_cache_suffix(position: &str) -> String {
    format!(".p{position}")
}

/// Returns a cache key suffix for badge style.
pub fn badge_style_cache_suffix(style: &str) -> String {
    format!(".s{style}")
}

/// Returns a cache key suffix for label style.
pub fn label_style_cache_suffix(style: &str) -> String {
    format!(".l{style}")
}

/// Returns a cache key suffix for badge direction.
pub fn badge_direction_cache_suffix(dir: &str) -> String {
    format!(".d{dir}")
}

/// Returns a cache key suffix for badge shape.
pub fn badge_shape_cache_suffix(shape: &str) -> String {
    format!(".sh{shape}")
}

/// Returns a cache key suffix for badge background.
pub fn badge_background_cache_suffix(background: &str) -> String {
    format!(".bg{background}")
}

/// Returns a cache key suffix for the backdrop edge inset.
///
/// Empty when the (position-gated) inset is zero, so the default configuration
/// keeps its existing cache keys — no migration needed. This mirrors the
/// optional `.x1` (poster split) and `.blur` (episode) tokens. Each axis is only
/// tokenized when it actually affects placement: horizontal for left/right
/// positions, vertical for top/bottom positions.
pub fn edge_inset_cache_suffix(position: BadgePosition, inset_x: i32, inset_y: i32) -> String {
    // Clamp to the supported range so an out-of-range stored value can't mint a
    // cache key (e.g. `.eh80`) that the renderer — which clamps to MAX_EDGE_INSET —
    // would never actually produce, splitting the cache for identical output.
    let inset_x = crate::services::db::clamp_edge_inset(inset_x);
    let inset_y = crate::services::db::clamp_edge_inset(inset_y);
    let mut out = String::new();
    if (position.is_left() || position.is_right()) && inset_x > 0 {
        out.push_str(&format!(".eh{inset_x}"));
    }
    if (position.is_top() || position.is_bottom()) && inset_y > 0 {
        out.push_str(&format!(".ev{inset_y}"));
    }
    out
}

/// Resolve an optional image size, defaulting to Medium.
pub fn resolve_image_size(size: Option<ImageSize>) -> ImageSize {
    size.unwrap_or(ImageSize::Medium)
}

/// Returns a cache key suffix for image size.
pub fn image_size_cache_suffix(size: Option<ImageSize>) -> &'static str {
    resolve_image_size(size).cache_suffix()
}

/// Build the cache suffix string from settings for a given image kind.
///
/// Exhaustively destructures `RenderSettings` so adding a field without
/// handling it here produces a compile error.
///
/// Uses `ratings_cache_suffix()` to predict the ratings portion from user
/// settings. For cache keys that reflect *actual* rendered badges, use
/// `settings_cache_suffix_with_ratings()` with a pre-computed ratings suffix.
pub fn settings_cache_suffix(
    settings: &RenderSettings,
    kind: cache::ImageType,
    image_size: Option<ImageSize>,
) -> String {
    let ratings_suffix = match kind {
        cache::ImageType::Poster => ratings::ratings_cache_suffix(&settings.ratings_order, &settings.ratings_exclude, settings.ratings_limit),
        cache::ImageType::Logo => ratings::ratings_cache_suffix(&settings.ratings_order, &settings.ratings_exclude, settings.logo_ratings_limit),
        cache::ImageType::Backdrop => ratings::ratings_cache_suffix(&settings.ratings_order, &settings.ratings_exclude, settings.backdrop_ratings_limit),
        cache::ImageType::Episode => ratings::ratings_cache_suffix(&settings.ratings_order, &settings.ratings_exclude, settings.episode_ratings_limit),
        cache::ImageType::Season => ratings::ratings_cache_suffix(&settings.ratings_order, &settings.ratings_exclude, settings.season_ratings_limit),
    };
    settings_cache_suffix_with_ratings(settings, kind, image_size, &ratings_suffix)
}

/// Build the cache suffix string using a pre-computed ratings suffix.
///
/// This variant accepts the `@xyz` ratings portion directly (e.g. from
/// `badges_cache_suffix()`) so callers can use the *actual* badge sources
/// rather than the predicted ones from user settings.
pub fn settings_cache_suffix_with_ratings(
    settings: &RenderSettings,
    kind: cache::ImageType,
    image_size: Option<ImageSize>,
    ratings_suffix: &str,
) -> String {
    // Exhaustive destructure ensures new fields trigger a compile error here.
    let RenderSettings {
        image_source: _,        // handled by code path selection, not suffix
        lang: _,                // handled by variant string, not suffix
        textless: _,            // handled by variant string, not suffix
        ratings_limit: _,
        ratings_order: _,
        ratings_exclude: _,     // folded into the ratings suffix via ratings_cache_suffix
        is_default: _,          // metadata, not a render setting
        poster_position: _,
        logo_ratings_limit: _,
        backdrop_ratings_limit: _,
        poster_badge_style: _,
        logo_badge_style: _,
        backdrop_badge_style: _,
        poster_label_style: _,
        logo_label_style: _,
        backdrop_label_style: _,
        poster_badge_direction: _,
        poster_badge_split: _,
        poster_fit: _,
        poster_badge_size: _,
        logo_badge_size: _,
        backdrop_badge_size: _,
        backdrop_position: _,
        backdrop_badge_direction: _,
        backdrop_edge_inset_x: _,
        backdrop_edge_inset_y: _,
        episode_ratings_limit: _,
        episode_badge_style: _,
        episode_label_style: _,
        episode_badge_size: _,
        episode_position: _,
        episode_badge_direction: _,
        episode_blur: _,
        poster_badge_shape: _,
        logo_badge_shape: _,
        backdrop_badge_shape: _,
        episode_badge_shape: _,
        poster_badge_background: _,
        logo_badge_background: _,
        backdrop_badge_background: _,
        episode_badge_background: _,
        season_ratings_limit: _,
        season_badge_style: _,
        season_label_style: _,
        season_badge_size: _,
        season_position: _,
        season_badge_direction: _,
        season_badge_shape: _,
        season_badge_background: _,
        poster_font_size: _,
        logo_font_size: _,
        backdrop_font_size: _,
        episode_font_size: _,
        season_font_size: _,
    } = settings;

    let resolved_size = resolve_image_size(image_size);
    let is_suffix = resolved_size.cache_suffix();
    let rs = ratings_suffix;

    match kind {
        cache::ImageType::Poster => {
            let ps = position_cache_suffix(settings.poster_position.as_str());
            // Pills always render horizontally, so normalize the style token to
            // match — keeps pill+vertical and pill+horizontal on one cache key.
            let bs = badge_style_cache_suffix(settings.poster_badge_style.for_shape(settings.poster_badge_shape).as_str());
            let ls = label_style_cache_suffix(settings.poster_label_style.as_str());
            let bd = badge_direction_cache_suffix(settings.poster_badge_direction.as_str());
            let bsz = settings.poster_badge_size.cache_suffix();
            let shp = badge_shape_cache_suffix(settings.poster_badge_shape.as_str());
            let bgd = badge_background_cache_suffix(settings.poster_badge_background.as_str());
            // Split badges onto opposite sides — only tokenized when enabled, so
            // the default (no split) keeps existing cache keys unchanged.
            let split = if settings.poster_badge_split { ".x1" } else { "" };
            // Poster aspect-ratio fit. `Native` (the default) emits no token, so
            // pre-feature poster cache keys — all native — stay valid and the
            // default reuses them. Opting into cover/pad/blur emits a token.
            let fit = settings.poster_fit.cache_suffix();
            // Font size. `Medium` (the default) emits no token, so pre-feature
            // cache keys stay valid; other sizes emit `.t{size}`.
            let fs = settings.poster_font_size.cache_suffix();
            // Shape/background sit immediately after badge size (before the
            // optional split token) so the v003 cache-key migration can insert
            // their defaults with a single uniform rule across all image types.
            format!("{rs}{ps}{bs}{ls}{bd}{bsz}{shp}{bgd}{fs}{split}{fit}{is_suffix}")
        }
        cache::ImageType::Logo => {
            let bs = badge_style_cache_suffix(settings.logo_badge_style.for_shape(settings.logo_badge_shape).as_str());
            let ls = label_style_cache_suffix(settings.logo_label_style.as_str());
            let bsz = settings.logo_badge_size.cache_suffix();
            let shp = badge_shape_cache_suffix(settings.logo_badge_shape.as_str());
            let bgd = badge_background_cache_suffix(settings.logo_badge_background.as_str());
            let fs = settings.logo_font_size.cache_suffix();
            format!("{rs}{bs}{ls}{bsz}{shp}{bgd}{fs}{is_suffix}")
        }
        cache::ImageType::Backdrop => {
            let ps = position_cache_suffix(settings.backdrop_position.as_str());
            let bs = badge_style_cache_suffix(settings.backdrop_badge_style.for_shape(settings.backdrop_badge_shape).as_str());
            let ls = label_style_cache_suffix(settings.backdrop_label_style.as_str());
            let bd = badge_direction_cache_suffix(settings.backdrop_badge_direction.as_str());
            let bsz = settings.backdrop_badge_size.cache_suffix();
            let shp = badge_shape_cache_suffix(settings.backdrop_badge_shape.as_str());
            let bgd = badge_background_cache_suffix(settings.backdrop_badge_background.as_str());
            // Edge inset sits after background (before image size) and is only
            // present when non-zero, so default backdrop keys are unchanged.
            let ei = edge_inset_cache_suffix(settings.backdrop_position, settings.backdrop_edge_inset_x, settings.backdrop_edge_inset_y);
            let fs = settings.backdrop_font_size.cache_suffix();
            format!("{rs}{ps}{bs}{ls}{bd}{bsz}{shp}{bgd}{fs}{ei}{is_suffix}")
        }
        cache::ImageType::Episode => {
            let ps = position_cache_suffix(settings.episode_position.as_str());
            let bs = badge_style_cache_suffix(settings.episode_badge_style.for_shape(settings.episode_badge_shape).as_str());
            let ls = label_style_cache_suffix(settings.episode_label_style.as_str());
            let bd = badge_direction_cache_suffix(settings.episode_badge_direction.as_str());
            let bsz = settings.episode_badge_size.cache_suffix();
            let shp = badge_shape_cache_suffix(settings.episode_badge_shape.as_str());
            let bgd = badge_background_cache_suffix(settings.episode_badge_background.as_str());
            let blur = if settings.episode_blur { ".blur" } else { "" };
            let fs = settings.episode_font_size.cache_suffix();
            format!("{rs}{ps}{bs}{ls}{bd}{bsz}{shp}{bgd}{fs}{blur}{is_suffix}")
        }
        cache::ImageType::Season => {
            // Seasons render as 2:3 posters using the season_* badge settings.
            // The `_s` kind prefix (see `season_variant`) and the `season-{id}-S{n}`
            // id_value keep these keys distinct from series posters, so no extra
            // season token is needed here.
            let ps = position_cache_suffix(settings.season_position.as_str());
            let bs = badge_style_cache_suffix(settings.season_badge_style.for_shape(settings.season_badge_shape).as_str());
            let ls = label_style_cache_suffix(settings.season_label_style.as_str());
            let bd = badge_direction_cache_suffix(settings.season_badge_direction.as_str());
            let bsz = settings.season_badge_size.cache_suffix();
            let shp = badge_shape_cache_suffix(settings.season_badge_shape.as_str());
            let bgd = badge_background_cache_suffix(settings.season_badge_background.as_str());
            let fs = settings.season_font_size.cache_suffix();
            format!("{rs}{ps}{bs}{ls}{bd}{bsz}{shp}{bgd}{fs}{is_suffix}")
        }
    }
}

/// Compute a stable 12-hex-char settings hash for CDN content-addressed URLs.
/// Two users with identical effective settings for the same image type produce
/// the same hash, enabling Cloudflare cache deduplication.
///
/// **Important:** Every field that affects rendered output must be included here.
/// When adding new settings, add them to the hash to prevent CDN cache collisions.
pub fn settings_hash(settings: &RenderSettings, kind: cache::ImageType, image_size: Option<ImageSize>) -> String {
    let mut hasher = Sha256::new();

    hasher.update(kind.label().as_bytes());
    hasher.update(b"\0");

    // Render-affecting settings (via exhaustive destructure in settings_cache_suffix)
    hasher.update(settings_cache_suffix(settings, kind, image_size).as_bytes());
    hasher.update(b"\0");

    // `ratings_exclude` independently: the predicted ratings suffix collapses an
    // excluded source that sits beyond the limit in the all-sources-present
    // prediction, but such configs still render differently for titles with
    // partial source availability. Hash a canonical exclude token so two configs
    // differing only in ratings_exclude never share a CDN URL.
    hasher.update(ratings::exclude_cache_token(&settings.ratings_exclude).as_bytes());
    hasher.update(b"\0");

    // Source-selection settings (not in cache suffix because handled by code path/variant)
    hasher.update(settings.image_source.as_str().as_bytes());
    hasher.update(b"\0");
    hasher.update(settings.lang.as_bytes());
    hasher.update(b"\0");
    hasher.update(if settings.textless { b"1" } else { b"0" });

    let hash = hasher.finalize();
    format!(
        "{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        hash[0], hash[1], hash[2], hash[3], hash[4], hash[5], hash[6], hash[7],
        hash[8], hash[9], hash[10], hash[11], hash[12], hash[13], hash[14], hash[15]
    )
}

/// 302 redirect response for CDN content-addressed URLs.
/// Compute `max-age` for CDN responses based on film age.
///
/// New/unreleased films change frequently (ratings settling) → short TTL.
/// Old films are stable → long TTL.  Maps the same release-date logic used
/// for internal cache staleness to CDN-appropriate durations:
///
/// - Unreleased / unknown release date → 1 day
/// - Just released → 1 day
/// - Linearly scales up to 1 year as film age approaches `max_age_secs`
/// - Older than `max_age_secs` → 1 year
pub fn compute_cdn_max_age(release_date: Option<&str>, min_stale_secs: u64, max_age_secs: u64) -> u64 {
    let stale = cache::compute_stale_secs(release_date, min_stale_secs, max_age_secs);
    if stale == 0 {
        // Film older than max_age — ratings are stable, cache for 1 year
        365 * 24 * 3600
    } else {
        // Use the staleness interval as the CDN TTL — the image won't be
        // regenerated before then anyway, so it's safe to cache that long.
        stale
    }
}

/// `public` lets the CDN cache the redirect at the edge so it can be served
/// during origin downtime.  The cache is keyed by the full URL (which includes
/// the API key), so one user's redirect is never served to another.
/// `stale-while-revalidate` allows the edge to keep serving the cached redirect
/// while the origin is unreachable.
pub fn cdn_redirect_response(location: &str) -> Response {
    (
        StatusCode::FOUND,
        [
            (header::LOCATION, location),
            (header::CACHE_CONTROL, "public, max-age=300, stale-while-revalidate=3600"),
        ],
    )
        .into_response()
}

/// Image response with dynamic CDN cache TTL for content-addressed `/c/` routes.
pub fn cdn_image_response(bytes: Bytes, max_age: u64, content_type: &'static str) -> Response {
    let swr = max_age.saturating_mul(7);
    let cache_control = format!("public, max-age={max_age}, stale-while-revalidate={swr}");
    (
        [
            (header::CONTENT_TYPE, header::HeaderValue::from_static(content_type)),
            // SAFETY: the format string above only produces ASCII digits and commas.
            (header::CACHE_CONTROL, header::HeaderValue::from_str(&cache_control).unwrap()),
        ],
        bytes,
    )
        .into_response()
}

/// Read available rating sources for a movie, checking the in-memory cache
/// before falling through to SQLite.
async fn read_available_ratings_cached(state: &AppState, id_key: &str) -> Option<String> {
    let db = state.db.clone();
    let min_stale = state.config.ratings_min_stale_secs;
    let max_age = state.config.ratings_max_age_secs;
    let id_key_owned = id_key.to_owned();
    state
        .available_ratings_cache
        .try_get_with(id_key.to_string(), async move {
            Ok::<_, std::convert::Infallible>(
                cache::read_available_ratings(&db, &id_key_owned, min_stale, max_age).await,
            )
        })
        .await
        .unwrap_or(None)
}

/// Persist available sources to SQLite and update the in-memory cache.
async fn upsert_available_ratings_cached(
    state: &AppState,
    id_key: &str,
    sources: &str,
    release_date: Option<&str>,
) {
    if let Err(e) = cache::upsert_available_ratings(&state.db, id_key, sources, release_date).await {
        tracing::warn!(error = %e, key = %id_key, "available_ratings upsert failed");
    }
    // Update the in-memory cache so subsequent requests don't hit SQLite
    state
        .available_ratings_cache
        .insert(id_key.to_string(), Some(sources.to_string()))
        .await;
}

/// Resolve an ID and fetch ratings.
///
/// `preference` is the caller's intent: `Series` for poster, logo and backdrop
/// endpoints, `Episode` for the episode endpoint. It decides what a bare TVDB
/// id means (see `id::ResolvePreference`). Under `Series`, an ID that still
/// resolves to an episode is transparently re-resolved to its parent series
/// *before* fetching ratings. This avoids wasted episode-level TMDB calls when
/// the caller only needs series-level data.
///
/// When `skip_ratings` is true, the external ratings fetch (OMDB, MDBList,
/// TMDB) is skipped entirely and an empty `RatingsResult` is returned.
/// Use this when the caller's ratings limit is 0, fetching ratings only
/// to discard them wastes rate-limit quota and stalls image delivery.
async fn resolve_with_ratings(
    state: &AppState,
    id_type: IdType,
    id_value: &str,
    preference: ResolvePreference,
    skip_ratings: bool,
) -> Result<(id::ResolvedId, ratings::RatingsResult, CrossIdInfo), AppError> {
    let id_resolve_start = Instant::now();
    let mut resolved = id::resolve(id_type, id_value, preference, &state.tmdb, &state.id_cache).await?;

    // When an episode or season ID hits a poster/logo/backdrop endpoint
    // (`Series` preference), re-resolve to the parent series so ratings and
    // assets are series-level. The episode and season endpoints pass their own
    // preference and keep the id as-is.
    if preference == ResolvePreference::Series {
        let show_tmdb_id = match resolved.media_type {
            MediaType::Episode => resolved.episode.as_ref().map(|ep| ep.show_tmdb_id),
            MediaType::Season => resolved.season.as_ref().map(|s| s.show_tmdb_id),
            _ => None,
        };
        if let Some(show_tmdb_id) = show_tmdb_id {
            let series_id = id::format_tmdb_id_value(show_tmdb_id, &MediaType::Tv, None, None);
            resolved = id::resolve(IdType::Tmdb, &series_id, ResolvePreference::Series, &state.tmdb, &state.id_cache).await?;
        }
    }

    let id_resolve_ms = id_resolve_start.elapsed().as_millis() as u64;

    let ratings_result = if skip_ratings {
        ratings::RatingsResult::default()
    } else {
        ratings::fetch_ratings(
            &resolved,
            &state.tmdb,
            state.omdb.as_ref(),
            state.mdblist.as_ref(),
            state.trakt.as_ref(),
            &state.ratings_cache,
        )
        .await?
    };

    if id_resolve_ms > SLOW_REQUEST_MS {
        tracing::warn!(
            id = %id_value,
            id_resolve_ms,
            "slow id resolution"
        );
    }

    let cross_ids = CrossIdInfo::from_resolved(&resolved, &ratings_result);
    Ok((resolved, ratings_result, cross_ids))
}

/// IDs available for cross-ID cache population, built from the resolved ID
/// with optional backfill from MDBList ratings response.
#[derive(Clone)]
struct CrossIdInfo {
    imdb_id: Option<String>,
    tmdb_id: u64,
    tvdb_id: Option<u64>,
    media_type: MediaType,
    release_date: Option<String>,
    episode: Option<id::EpisodeInfo>,
    season: Option<id::SeasonInfo>,
}

impl CrossIdInfo {
    /// Build from a resolved ID, merging in any extra IDs from the ratings response.
    fn from_resolved(resolved: &id::ResolvedId, ratings: &ratings::RatingsResult) -> Self {
        Self {
            imdb_id: resolved.imdb_id.clone().or_else(|| ratings.imdb_id.clone()),
            tmdb_id: resolved.tmdb_id,
            tvdb_id: resolved.tvdb_id.or(ratings.tvdb_id),
            media_type: resolved.media_type,
            release_date: resolved.release_date.clone(),
            episode: resolved.episode.clone(),
            season: resolved.season.clone(),
        }
    }
}

/// The imdb/tvdb alternate id under which a render is cross-id cached. For
/// seasons the external ids are the *show's*, so the alternate is written in
/// the `season-{show_ext_id}-S{n}` form the imdb/tvdb season endpoints accept;
/// a season without `SeasonInfo` (never produced by the resolver) gets no
/// external alternates rather than shadowing the show's own cache entries.
fn external_alternate_id(media_type: &MediaType, season: Option<&id::SeasonInfo>, ext_id: &str) -> Option<String> {
    match media_type {
        MediaType::Season => season.map(|s| format!("season-{ext_id}-S{}", s.season_number)),
        _ => Some(ext_id.to_string()),
    }
}

/// Spawn a background task to write cache entries for all alternate IDs.
/// Uses `CrossIdInfo` to determine alternate ID paths.
/// All writes are best-effort — errors are logged but not propagated.
/// Does NOT populate memory cache; alternate keys get promoted on first actual request.
fn spawn_cross_id_cache(
    state: &AppState,
    cross_ids: CrossIdInfo,
    id_type: IdType,
    cache_suffix: String,
    image_type: cache::ImageType,
    bytes: Bytes,
) {
    let permit = match state.cross_id_semaphore.clone().try_acquire_owned() {
        Ok(p) => p,
        Err(_) => {
            tracing::debug!("cross-id cache skipped: semaphore full");
            return;
        }
    };
    let state = state.clone();
    tokio::spawn(async move {
        let _permit = permit;

        // Build list of (id_type_str, id_value) for alternate IDs
        let mut alternates: Vec<(&str, String)> = Vec::new();

        // Seasons have no imdb/tvdb ids of their own: `resolved.imdb_id` /
        // `tvdb_id` are the *show's*. Their alternates must be written in the
        // `season-{show_id}-S{n}` form those endpoints accept, never under the
        // bare show id (which would shadow the show's own poster cache entries
        // and be unreachable by a season request or a season purge).
        if let Some(ref imdb_id) = cross_ids.imdb_id {
            if id_type != IdType::Imdb {
                if let Some(alt) = external_alternate_id(&cross_ids.media_type, cross_ids.season.as_ref(), imdb_id) {
                    alternates.push(("imdb", alt));
                }
            }
        }
        {
            let tmdb_val = format_tmdb_id_value(cross_ids.tmdb_id, &cross_ids.media_type, cross_ids.episode.as_ref(), cross_ids.season.as_ref());
            if id_type != IdType::Tmdb {
                alternates.push(("tmdb", tmdb_val));
            }
        }
        if let Some(tvdb_id) = cross_ids.tvdb_id {
            if id_type != IdType::Tvdb {
                if let Some(alt) = external_alternate_id(&cross_ids.media_type, cross_ids.season.as_ref(), &tvdb_id.to_string()) {
                    alternates.push(("tvdb", alt));
                }
            }
        }

        let mut set = tokio::task::JoinSet::new();
        for (alt_type, alt_value) in &alternates {
            let cache_value = format!("{alt_value}{cache_suffix}");
            let alt_cache_path = match cache::typed_cache_path(&state.config.cache_dir, image_type, alt_type, &cache_value) {
                Ok(p) => p,
                Err(e) => {
                    tracing::warn!(error = %e, alt_type, alt_value, "cross-id cache path failed");
                    continue;
                }
            };
            let alt_cache_key = format!("{alt_type}/{alt_value}{cache_suffix}");

            let state = state.clone();
            let bytes = bytes.clone();
            let release_date = cross_ids.release_date.clone();
            let external_cache_only = state.config.external_cache_only;
            set.spawn(async move {
                if !external_cache_only {
                    if let Err(e) = cache::write(&alt_cache_path, &bytes).await {
                        tracing::warn!(error = %e, key = %alt_cache_key, "cross-id cache write failed");
                    }
                }
                if let Err(e) = cache::upsert_meta_db(&state.db, &alt_cache_key, release_date.as_deref(), image_type).await {
                    tracing::warn!(error = %e, key = %alt_cache_key, "cross-id meta write failed");
                }
            });
        }
        while let Some(result) = set.join_next().await {
            if let Err(e) = result {
                tracing::error!(error = %e, "cross-id cache task panicked");
            }
        }
    });
}

/// Write a freshly rendered image to disk cache, update the meta DB, and
/// distribute to cross-ID cache entries. Returns the final `Bytes`.
///
/// Cache write failures are logged but do not fail the request — the image is
/// already rendered and should still be served to the caller.
async fn post_render_cache(
    state: &AppState,
    rendered: Vec<u8>,
    cache_path: &std::path::Path,
    cache_key: &str,
    release_date: Option<&str>,
    image_type: cache::ImageType,
    cross_ids: CrossIdInfo,
    id_type: IdType,
    cache_suffix: String,
) -> Bytes {
    if !state.config.external_cache_only {
        if let Err(e) = cache::write(cache_path, &rendered).await {
            tracing::warn!(cache_key, error = %e, "failed to write image to disk cache");
        }
    }
    if let Err(e) = cache::upsert_meta_db(&state.db, cache_key, release_date, image_type).await {
        tracing::warn!(cache_key, error = %e, "failed to upsert cache meta DB");
    }
    let bytes = Bytes::from(rendered);
    spawn_cross_id_cache(state, cross_ids, id_type, cache_suffix, image_type, bytes.clone());
    bytes
}

/// Check in-memory and filesystem caches for a cached image, triggering a
/// background refresh when the entry is stale.  Returns `Ok(Some(bytes))` on
/// cache hit, `Ok(None)` on miss.
///
/// `on_stale` is called when a stale entry is found — it should spawn a
/// background refresh task.
async fn check_caches(
    state: &AppState,
    cache_key: &str,
    cache_path: &std::path::Path,
    on_stale: impl Fn(&AppState, &str, &std::path::Path),
) -> Result<Option<Bytes>, AppError> {
    // Check in-memory cache
    if let Some(entry) = state.image_mem_cache.get(cache_key).await {
        if !state.config.external_cache_only
            && entry.last_checked.elapsed() >= std::time::Duration::from_secs(60)
        {
            let release_date = cache::read_meta_db(&state.db, cache_key).await;
            let stale_secs = cache::compute_stale_secs(
                release_date.as_deref(),
                state.config.ratings_min_stale_secs,
                state.config.ratings_max_age_secs,
            );
            if let Some(fs_entry) = cache::read(cache_path, stale_secs).await
                && fs_entry.is_stale
            {
                on_stale(state, cache_key, cache_path);
            }
            state
                .image_mem_cache
                .insert(
                    cache_key.to_string(),
                    MemCacheEntry {
                        bytes: entry.bytes.clone(),
                        last_checked: Instant::now(),
                    },
                )
                .await;
        }
        return Ok(Some(entry.bytes.clone()));
    }

    // No filesystem cache when external_cache_only — no files or metadata on disk
    if state.config.external_cache_only {
        return Ok(None);
    }

    // Check filesystem cache
    let release_date = cache::read_meta_db(&state.db, cache_key).await;
    let stale_secs = cache::compute_stale_secs(
        release_date.as_deref(),
        state.config.ratings_min_stale_secs,
        state.config.ratings_max_age_secs,
    );
    if let Some(entry) = cache::read(cache_path, stale_secs).await {
        if entry.is_stale {
            on_stale(state, cache_key, cache_path);
        }
        let bytes: Bytes = entry.bytes.into();
        state
            .image_mem_cache
            .insert(
                cache_key.to_string(),
                MemCacheEntry {
                    bytes: bytes.clone(),
                    last_checked: Instant::now(),
                },
            )
            .await;
        return Ok(Some(bytes));
    }

    Ok(None)
}

pub async fn handle_inner(
    state: &AppState,
    id_type_str: &str,
    id_value_jpg: &str,
    mut settings: RenderSettings,
    image_size: Option<ImageSize>,
) -> Result<(Bytes, Option<String>), AppError> {
    let request_start = Instant::now();
    let id_type = IdType::parse(id_type_str)?;
    let id_value = id_value_jpg.strip_suffix(".jpg").unwrap_or(id_value_jpg);

    // Reject path traversal, null bytes, etc. before any network calls
    cache::validate_id_value(id_value)?;

    // Resolve "default" badge direction and style early, before cache key construction
    settings.poster_badge_direction = settings.poster_badge_direction.resolve(settings.poster_position);
    settings.poster_badge_style = settings.poster_badge_style.resolve(settings.poster_badge_direction);

    // Without a fanart client the fanart path can only ever fall back to TMDB,
    // so treat it as a TMDB request (same cache key) and keep the fast path.
    let use_fanart = settings.image_source.is_fanart() && state.fanart.is_some();
    let id_key = format!("{id_type_str}/{id_value}");
    let variant = tmdb_poster_variant(&settings.lang, settings.textless);

    // Fast path (non-fanart): try to reconstruct the cache key from SQLite-stored
    // available sources, avoiding external API calls entirely on cache hits.
    if !use_fanart {
        let fast_path_start = Instant::now();
        // When ratings are disabled the suffix is always "@" regardless of which
        // sources a title actually has, skip the SQLite lookup entirely.
        let fast_path_available = if settings.ratings_limit == 0 {
            Some(String::new())
        } else {
            read_available_ratings_cached(state, &id_key).await
        };
        if let Some(available) = fast_path_available {
            let available_ratings_ms = fast_path_start.elapsed().as_millis() as u64;
            let ratings_suffix = ratings::badges_suffix_from_available(&available, &settings.ratings_order, &settings.ratings_exclude, settings.ratings_limit);
            let suffix = settings_cache_suffix_with_ratings(&settings, cache::ImageType::Poster, image_size, &ratings_suffix);
            let cache_value = format!("{id_value}{variant}{suffix}");
            let cache_path = cache::typed_cache_path(&state.config.cache_dir, cache::ImageType::Poster, id_type_str, &cache_value)?;
            let cache_key = format!("{id_type_str}/{cache_value}");

            let cache_suffix: Arc<str> = suffix.into();
            {
                let id_value = id_value.to_string();
                let cache_suffix = cache_suffix.clone();
                let settings = settings.clone();
                let cache_check_start = Instant::now();
                if let Some(bytes) = check_caches(state, &cache_key, &cache_path, |s, k, p| {
                    trigger_background_refresh(s, k, p, id_type, &id_value, &cache_suffix, &settings, image_size);
                }).await? {
                    let cache_check_ms = cache_check_start.elapsed().as_millis() as u64;
                    let meta_start = Instant::now();
                    let release_date = cache::read_meta_db(&state.db, &cache_key).await;
                    let meta_ms = meta_start.elapsed().as_millis() as u64;
                    let total_ms = request_start.elapsed().as_millis() as u64;
                    if total_ms > SLOW_REQUEST_MS {
                        tracing::warn!(
                            id = %id_key,
                            total_ms,
                            available_ratings_ms,
                            cache_check_ms,
                            meta_db_ms = meta_ms,
                            "slow poster request (fast path hit)"
                        );
                    }
                    return Ok((bytes, release_date));
                }
            }
            let total_fast_path_ms = fast_path_start.elapsed().as_millis() as u64;
            if total_fast_path_ms > SLOW_REQUEST_MS {
                tracing::warn!(
                    id = %id_key,
                    total_fast_path_ms,
                    available_ratings_ms,
                    "slow fast path — cache miss, falling to slow path"
                );
            }
        }
    }

    // Slow path: resolve ID and fetch ratings (moka-cached, so still fast on
    // repeat requests within the 30-min TTL). Episodes are uplifted to their
    // parent series — the poster endpoint returns series-level assets.
    let slow_path_start = Instant::now();
    let resolve_start = Instant::now();
    let skip_ratings = settings.ratings_limit == 0;
    let (resolved, ratings_result, cross_ids) =
        resolve_with_ratings(state, id_type, id_value, ResolvePreference::Series, skip_ratings).await?;
    let resolve_ms = resolve_start.elapsed().as_millis() as u64;

    // Persist available sources for future fast-path lookups (always write,
    // even with external_cache_only — this is an optimization index, not a
    // disk cache, and the fast path depends on it).
    // Skip when ratings are disabled: we have no real source data to store,
    // and writing "" would erase any previously cached good data.
    if !skip_ratings {
        let sources = ratings::available_sources_string(&ratings_result.badges);
        upsert_available_ratings_cached(state, &id_key, &sources, cross_ids.release_date.as_deref()).await;
    }

    // Fanart-preferred requests are served entirely by `try_fanart_path`: a
    // cached fanart render, else a cached fallback render (with fanart retried in
    // the background), else a fresh render — fanart when available, TMDB
    // otherwise. The user's badge/position settings are preserved either way;
    // only the image source changes. A generation error falls through to the
    // TMDB path below, which may still have a cached render — but it does not
    // re-render, since that would repeat the same TMDB download that just failed.
    let mut fanart_gen_error: Option<AppError> = None;
    if use_fanart {
        let fanart_start = Instant::now();
        match try_fanart_path(state, cache::ImageType::Poster, id_type_str, id_value, id_type, &resolved, &ratings_result, &cross_ids, &settings, image_size).await? {
            FanartPath::Served(bytes, outcome) => {
                let total_ms = request_start.elapsed().as_millis() as u64;
                if total_ms > SLOW_REQUEST_MS {
                    tracing::warn!(
                        id = %id_key,
                        total_ms,
                        resolve_ms,
                        fanart_ms = fanart_start.elapsed().as_millis() as u64,
                        outcome = outcome.as_str(),
                        "slow poster request (fanart path)"
                    );
                }
                return Ok((bytes, cross_ids.release_date));
            }
            FanartPath::GenerationFailed(e) => fanart_gen_error = Some(e),
        }
    }

    // TMDB path (default, or fanart fallback)
    let settings = &settings;

    let badges = ratings::apply_rating_preferences(ratings_result.badges, &settings.ratings_order, &settings.ratings_exclude, settings.ratings_limit);
    let ratings_suffix = ratings::badges_cache_suffix(&badges);

    let suffix = settings_cache_suffix_with_ratings(settings, cache::ImageType::Poster, image_size, &ratings_suffix);
    let cache_value = format!("{id_value}{variant}{suffix}");
    let cache_path = cache::typed_cache_path(&state.config.cache_dir, cache::ImageType::Poster, id_type_str, &cache_value)?;
    let cache_key = format!("{id_type_str}/{cache_value}");

    // Check caches (memory → filesystem)
    let cache_suffix: Arc<str> = suffix.into();
    let release_date = cross_ids.release_date.clone();
    {
        let id_type = id_type;
        let id_value = id_value.to_string();
        let cache_suffix = cache_suffix.clone();
        let settings = settings.clone();
        let slow_cache_check_start = Instant::now();
        if let Some(bytes) = check_caches(state, &cache_key, &cache_path, |s, k, p| {
            trigger_background_refresh(s, k, p, id_type, &id_value, &cache_suffix, &settings, image_size);
        }).await? {
            let total_ms = request_start.elapsed().as_millis() as u64;
            if total_ms > SLOW_REQUEST_MS {
                tracing::warn!(
                    id = %id_key,
                    total_ms,
                    resolve_ms,
                    cache_check_ms = slow_cache_check_start.elapsed().as_millis() as u64,
                    "slow poster request (slow path cache hit)"
                );
            }
            return Ok((bytes, release_date));
        }
    }

    if let Some(e) = fanart_gen_error {
        return Err(e);
    }

    // Request coalescing — concurrent requests for the same poster share one generation
    let generate_start = Instant::now();
    let state2 = state.clone();
    let cache_key2 = cache_key.clone();
    let cache_path2 = cache_path.clone();
    let settings2 = settings.clone();
    let bytes: Bytes = state
        .image_inflight
        .try_get_with(cache_key.clone(), async move {
            let (rendered, rd, _used_fanart, gen_cross_ids) =
                generate_poster_with_source(&state2, &resolved, badges, &cross_ids, &settings2, image_size, if use_fanart { FanartInput::Skip } else { FanartInput::Try }).await?;
            let bytes = post_render_cache(&state2, rendered, &cache_path2, &cache_key2, rd.as_deref(), cache::ImageType::Poster, gen_cross_ids, id_type, cache_suffix.to_string()).await;
            Ok::<_, AppError>(bytes)
        })
        .await
        .map_err(AppError::from_cached)?;

    let total_ms = request_start.elapsed().as_millis() as u64;
    if total_ms > SLOW_REQUEST_MS {
        tracing::warn!(
            id = %id_key,
            total_ms,
            resolve_ms,
            generate_ms = generate_start.elapsed().as_millis() as u64,
            slow_path_ms = slow_path_start.elapsed().as_millis() as u64,
            "slow poster request (generated)"
        );
    }

    // Insert into memory cache
    state
        .image_mem_cache
        .insert(
            cache_key,
            MemCacheEntry {
                bytes: bytes.clone(),
                last_checked: Instant::now(),
            },
        )
        .await;
    Ok((bytes, release_date))
}

/// Build a fanart cache key and filesystem path from a variant suffix (e.g. "_f_tl").
fn fanart_variant_paths(
    cache_dir: &str,
    id_type_str: &str,
    id_value: &str,
    variant: &str,
    suffix: &str,
    image_type: cache::ImageType,
) -> Result<(String, std::path::PathBuf), AppError> {
    let cache_key = format!("{id_type_str}/{id_value}{variant}{suffix}");
    let cache_path_base = format!("{id_value}{variant}{suffix}");
    let cache_path = cache::typed_cache_path(cache_dir, image_type, id_type_str, &cache_path_base)?;
    Ok((cache_key, cache_path))
}

/// Variant token for a fanart-preferred poster that had to fall back to TMDB art
/// (fanart had no match, or was unreachable). Longer than any valid `lang`
/// (max 5 chars), so it can never collide with a `_f_{lang}` variant.
const FANART_FALLBACK_VARIANT: &str = "_f_fallback";

/// Negative-cache key recording a recent fanart failure for a title + image kind.
fn fanart_failure_key(id_type_str: &str, id_value: &str, kind_prefix: &str) -> String {
    format!("{id_type_str}/{id_value}{kind_prefix}_f_err")
}

/// How a fanart-preferred poster request was satisfied (for slow-request logs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FanartServed {
    /// A cached fanart render.
    CacheHit,
    /// A cached TMDB-fallback render (fanart retried in the background if due).
    FallbackCacheHit,
    /// Rendered on this request.
    Generated,
}

impl FanartServed {
    fn as_str(self) -> &'static str {
        match self {
            FanartServed::CacheHit => "cache_hit",
            FanartServed::FallbackCacheHit => "fallback_cache_hit",
            FanartServed::Generated => "generated",
        }
    }
}

/// Everything needed to (re)generate a fanart-preferred poster, owned so it
/// can move into a coalesced or background task.
///
/// `kind` is `Poster` or `Season`. Seasons share this pipeline (they are 2:3
/// posters with their own art and `season_*` settings); every season key —
/// fanart variants, the fallback variant and the negative/failure keys —
/// carries the `_s` kind prefix so it never collides with the show's poster.
#[derive(Clone)]
struct FanartPosterCtx {
    kind: cache::ImageType,
    id_type: IdType,
    id_type_str: String,
    id_value: String,
    resolved: id::ResolvedId,
    badges: Vec<ratings::RatingBadge>,
    cross_ids: CrossIdInfo,
    settings: RenderSettings,
    image_size: Option<ImageSize>,
    /// Settings + ratings cache suffix shared by every fanart variant.
    suffix: String,
}

impl FanartPosterCtx {
    fn id_key(&self) -> String {
        format!("{}/{}", self.id_type_str, self.id_value)
    }
    /// `""` for posters (keys unchanged), `_s` for seasons.
    fn kind_prefix(&self) -> &'static str {
        self.kind.kind_prefix()
    }
    fn textless_neg_key(&self) -> String {
        format!("{}{}_f_tl_neg", self.id_key(), self.kind_prefix())
    }
    fn lang_neg_key(&self) -> String {
        format!("{}{}_f_{}_neg", self.id_key(), self.kind_prefix(), self.settings.lang)
    }
    fn failure_key(&self) -> String {
        fanart_failure_key(&self.id_type_str, &self.id_value, self.kind_prefix())
    }
    /// Cache variant for a render that used fanart art from `tier`.
    fn fanart_variant(&self, tier: PosterMatch) -> String {
        match tier {
            PosterMatch::Textless => format!("{}_f_tl", self.kind_prefix()),
            PosterMatch::Language => format!("{}_f_{}", self.kind_prefix(), self.settings.lang),
        }
    }
    /// The fallback render depends on lang/textless (TMDB(lang) → TMDB(default)).
    fn fallback_variant(&self) -> String {
        format!("{}{FANART_FALLBACK_VARIANT}{}", self.kind_prefix(), tmdb_poster_variant(&self.settings.lang, self.settings.textless))
    }
    fn paths(&self, cache_dir: &str, variant: &str) -> Result<(String, std::path::PathBuf), AppError> {
        fanart_variant_paths(cache_dir, &self.id_type_str, &self.id_value, variant, &self.suffix, self.kind)
    }
}

/// Record a fanart poster attempt in the negative caches — "no art" in the
/// long-lived `fanart_negative`, a failure in the short-lived `fanart_failed`.
async fn record_fanart_poster_outcome(state: &AppState, ctx: &FanartPosterCtx, fetch: &FanartFetch) {
    let textless = ctx.settings.textless;
    match fetch {
        FanartFetch::Found(r) => {
            if textless && r.match_tier == PosterMatch::Language {
                state.fanart_negative.insert(ctx.textless_neg_key(), ()).await;
            }
        }
        FanartFetch::NoArt => {
            if textless {
                state.fanart_negative.insert(ctx.textless_neg_key(), ()).await;
            }
            state.fanart_negative.insert(ctx.lang_neg_key(), ()).await;
        }
        FanartFetch::Failed => {
            state.fanart_failed.insert(ctx.failure_key(), ()).await;
        }
    }
}

/// Contact fanart for this poster and record the outcome *before* any TMDB
/// work, so a fanart failure is remembered even if the TMDB fallback then
/// fails too. `None` when no fanart client is configured.
async fn attempt_fanart_poster(state: &AppState, ctx: &FanartPosterCtx) -> Option<FanartFetch> {
    let fetch = fetch_fanart_poster(state, &ctx.resolved, &ctx.settings, ctx.kind).await?;
    record_fanart_poster_outcome(state, ctx, &fetch).await;
    Some(fetch)
}

/// Render a fanart-preferred poster and cache it under the key matching what was
/// actually used: `_f_tl` / `_f_{lang}` for fanart art, the fallback variant for
/// TMDB art.
async fn render_fanart_poster(
    state: &AppState,
    ctx: &FanartPosterCtx,
    fanart: FanartInput,
) -> Result<Bytes, AppError> {
    let (rendered, rd, outcome, gen_cross_ids) = if ctx.kind == cache::ImageType::Season {
        generate_season_with_source(
            state, &ctx.resolved, ctx.badges.clone(), &ctx.cross_ids, &ctx.settings, ctx.image_size, fanart,
        )
        .await?
    } else {
        generate_poster_with_source(
            state, &ctx.resolved, ctx.badges.clone(), &ctx.cross_ids, &ctx.settings, ctx.image_size, fanart,
        )
        .await?
    };

    let variant = match outcome {
        FanartOutcome::Found(tier) => ctx.fanart_variant(tier),
        FanartOutcome::NoArt | FanartOutcome::Failed | FanartOutcome::NotAttempted => ctx.fallback_variant(),
    };

    let (cache_key, cache_path) = ctx.paths(&state.config.cache_dir, &variant)?;
    let cache_suffix = format!("{variant}{}", ctx.suffix);
    let bytes = post_render_cache(state, rendered, &cache_path, &cache_key, rd.as_deref(), ctx.kind, gen_cross_ids, ctx.id_type, cache_suffix).await;
    state
        .image_mem_cache
        .insert(cache_key, MemCacheEntry { bytes: bytes.clone(), last_checked: Instant::now() })
        .await;
    Ok(bytes)
}

/// Render a fanart-preferred poster (fanart art if available, else the TMDB
/// fallback), recording the fanart outcome in the negative caches.
///
/// With `try_fanart = false` (fanart known missing / recently failed) only the
/// fallback is rendered, without contacting fanart.
async fn regenerate_fanart_poster(
    state: &AppState,
    ctx: &FanartPosterCtx,
    try_fanart: bool,
) -> Result<Bytes, AppError> {
    // Titles without a TMDB poster_path fail generation regardless — don't
    // contact fanart for them (same as before fanart was prefetched here).
    let input = if try_fanart && ctx.resolved.poster_path.is_some() {
        match attempt_fanart_poster(state, ctx).await {
            Some(fetch) => FanartInput::Prefetched(fetch),
            None => FanartInput::Skip,
        }
    } else {
        FanartInput::Skip
    };
    render_fanart_poster(state, ctx, input).await
}

/// Take a `refresh_locks` slot for `lock_key` and run `job` in the background,
/// releasing the slot when it finishes. No-op if a job already holds the slot.
fn spawn_locked<F>(state: &AppState, lock_key: String, job: F)
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    if state.refresh_locks.contains_key(&lock_key) {
        return;
    }
    state.refresh_locks.insert(lock_key.clone(), ());
    let state = state.clone();
    tokio::spawn(async move {
        job.await;
        state.refresh_locks.invalidate(&lock_key);
    });
}

/// Regenerate a fanart-preferred poster off the request path (deduplicated per
/// fallback key via `refresh_locks`). Used when a fallback render is served
/// from cache: fanart is retried — or the stale fallback refreshed — without
/// making the request wait on fanart.
fn spawn_fanart_poster_regen(state: &AppState, ctx: FanartPosterCtx, try_fanart: bool) {
    let Ok((lock_key, _)) = ctx.paths(&state.config.cache_dir, &ctx.fallback_variant()) else { return };
    let st = state.clone();
    let key = lock_key.clone();
    spawn_locked(state, lock_key, async move {
        tracing::debug!(key = %key, try_fanart, "background fanart poster regeneration started");
        if let Err(e) = regenerate_fanart_poster(&st, &ctx, try_fanart).await {
            tracing::warn!(key = %key, error = %e, "background fanart poster regeneration failed");
        }
    });
}

/// Background refresh of a *stale* cached fanart render (`_f_tl` / `_f_{lang}`).
///
/// - fanart failed recently → nothing to do; keep serving the existing render.
/// - fanart fails now → the failure is recorded; the existing render is kept.
/// - fanart art found → re-rendered under its fanart key.
/// - fanart has no art any more → the TMDB fallback is rendered under the
///   fallback key and "no art" negative-cached, exactly like the foreground path
///   (later requests then skip the stale fanart variant).
fn spawn_fanart_variant_refresh(state: &AppState, ctx: FanartPosterCtx, cache_key: String) {
    let st = state.clone();
    let key = cache_key.clone();
    spawn_locked(state, cache_key, async move {
        if st.fanart_failed.get(&ctx.failure_key()).await.is_some() {
            return;
        }
        tracing::info!(key = %key, "background refresh started");
        let fetch = match attempt_fanart_poster(&st, &ctx).await {
            None | Some(FanartFetch::Failed) => return,
            Some(fetch) => fetch,
        };
        if let Err(e) = render_fanart_poster(&st, &ctx, FanartInput::Prefetched(fetch)).await {
            tracing::error!(key = %key, error = %e, "background refresh failed");
        }
    });
}

/// Result of [`try_fanart_path`].
enum FanartPath {
    Served(Bytes, FanartServed),
    /// Nothing cached and rendering failed; the caller may still serve another
    /// cached render but should not re-render (the same downloads just failed).
    GenerationFailed(AppError),
}

/// Serve a fanart-preferred poster: cached fanart render → cached fallback
/// render → fresh generation.
///
/// A cached fallback render is served *without* contacting fanart. Whether to
/// retry fanart used to be decided only by the in-memory negative cache, and the
/// fallback render lived under the plain TMDB key that this path never checked,
/// so after a restart or TTL expiry every request blocked on a fresh fanart
/// attempt even though a servable render sat on disk. Now that attempt runs in
/// the background and upgrades the cache to a fanart render when it succeeds.
///
/// `kind` is `Poster` or `Season` (season posters run through the same path,
/// with `season_*` settings and `_s`-prefixed keys).
///
/// Accepts pre-resolved data from the caller to avoid duplicate resolve+fetch work.
async fn try_fanart_path(
    state: &AppState,
    kind: cache::ImageType,
    id_type_str: &str,
    id_value: &str,
    id_type: IdType,
    resolved: &id::ResolvedId,
    ratings_result: &ratings::RatingsResult,
    cross_ids: &CrossIdInfo,
    settings: &RenderSettings,
    image_size: Option<ImageSize>,
) -> Result<FanartPath, AppError> {
    debug_assert!(matches!(kind, cache::ImageType::Poster | cache::ImageType::Season));
    let ratings_limit = if kind == cache::ImageType::Season { settings.season_ratings_limit } else { settings.ratings_limit };
    let badges = ratings::apply_rating_preferences(ratings_result.badges.clone(), &settings.ratings_order, &settings.ratings_exclude, ratings_limit);
    let ratings_suffix = ratings::badges_cache_suffix(&badges);
    // Compute settings suffix once for all fanart variants
    let suffix = settings_cache_suffix_with_ratings(settings, kind, image_size, &ratings_suffix);
    let ctx = FanartPosterCtx {
        kind,
        id_type,
        id_type_str: id_type_str.to_string(),
        id_value: id_value.to_string(),
        resolved: resolved.clone(),
        badges,
        cross_ids: cross_ids.clone(),
        settings: settings.clone(),
        image_size,
        suffix,
    };

    // When textless is requested but we know it's unavailable (negative cache),
    // skip the textless key and go straight to language.
    let textless_known_missing = settings.textless
        && state.fanart_negative.get(&ctx.textless_neg_key()).await.is_some();
    let lang_known_missing = state.fanart_negative.get(&ctx.lang_neg_key()).await.is_some();
    let all_known_missing = lang_known_missing && (!settings.textless || textless_known_missing);
    let recently_failed = state.fanart_failed.get(&ctx.failure_key()).await.is_some();
    // Don't contact fanart when the answer is already known.
    let fanart_blocked = all_known_missing || recently_failed;

    // 1. Cached fanart renders (textless first if requested, then language).
    //    A stale one is refreshed through the fanart-aware path, so a fanart
    //    outage never overwrites it with TMDB art.
    let mut variants_to_check: Vec<String> = Vec::new();
    if settings.textless && !textless_known_missing {
        variants_to_check.push(ctx.fanart_variant(PosterMatch::Textless));
    }
    if !lang_known_missing {
        variants_to_check.push(ctx.fanart_variant(PosterMatch::Language));
    }
    for variant in &variants_to_check {
        let (cache_key, cache_path) = ctx.paths(&state.config.cache_dir, variant)?;
        if let Some(bytes) = check_caches(state, &cache_key, &cache_path, |s, k, _p| {
            spawn_fanart_variant_refresh(s, ctx.clone(), k.to_string());
        })
        .await?
        {
            return Ok(FanartPath::Served(bytes, FanartServed::CacheHit));
        }
    }

    // 2. Cached fallback render — serve it now; retry fanart (or refresh a
    //    stale fallback) in the background.
    let (fb_key, fb_path) = ctx.paths(&state.config.cache_dir, &ctx.fallback_variant())?;
    let fb_hit = check_caches(state, &fb_key, &fb_path, |s, _k, _p| {
        spawn_fanart_poster_regen(s, ctx.clone(), !fanart_blocked);
    })
    .await?;
    if let Some(bytes) = fb_hit {
        if !fanart_blocked {
            spawn_fanart_poster_regen(state, ctx, true);
        }
        return Ok(FanartPath::Served(bytes, FanartServed::FallbackCacheHit));
    }

    // 3. Nothing cached — render now. Coalesced so a burst of requests for the
    //    same poster shares one fanart attempt and one render.
    let inflight_key = format!("{fb_key}#gen");
    let state2 = state.clone();
    let result = state
        .image_inflight
        .try_get_with(inflight_key.clone(), async move {
            regenerate_fanart_poster(&state2, &ctx, !fanart_blocked).await
        })
        .await
        .map_err(AppError::from_cached);
    // The render is already cached (memory + disk) under its real key, which is
    // what purges target. Don't let this coalescing entry outlive the request,
    // or a single-variant purge within image_inflight's TTL would be undone by
    // re-serving the purged bytes from here.
    state.image_inflight.invalidate(&inflight_key).await;
    match result {
        Ok(bytes) => Ok(FanartPath::Served(bytes, FanartServed::Generated)),
        Err(e) => {
            tracing::warn!(error = %e, "fanart poster generation failed");
            Ok(FanartPath::GenerationFailed(e))
        }
    }
}

/// Spawn a background refresh task. The `generate` future produces
/// `(image_bytes, release_date, image_type, cross_id_info)` on success.
/// `cross_id` optionally provides (id_type, cache_suffix) for cross-ID cache writes.
fn spawn_background_refresh<F>(
    state: &AppState,
    cache_key: &str,
    cache_path: &std::path::Path,
    cross_id: Option<(IdType, String)>,
    generate: F,
)
where
    F: std::future::Future<Output = Result<(Vec<u8>, Option<String>, cache::ImageType, CrossIdInfo), AppError>>
        + Send
        + 'static,
{
    if state.refresh_locks.contains_key(cache_key) {
        return;
    }
    state.refresh_locks.insert(cache_key.to_string(), ());
    let state = state.clone();
    let cache_path = cache_path.to_path_buf();
    let cache_key = cache_key.to_string();
    tokio::spawn(async move {
        tracing::info!(key = %cache_key, "background refresh started");
        match generate.await {
            Ok((bytes, rd, image_type, cross_ids)) => {
                if !state.config.external_cache_only {
                    if let Err(e) = cache::write(&cache_path, &bytes).await {
                        tracing::error!(error = %e, "failed to write cache");
                    }
                }
                if let Err(e) =
                    cache::upsert_meta_db(&state.db, &cache_key, rd.as_deref(), image_type).await
                {
                    tracing::error!(error = %e, "failed to write meta to db");
                }
                let bytes = Bytes::from(bytes);
                if let Some((id_type, suffix)) = cross_id {
                    spawn_cross_id_cache(&state, cross_ids, id_type, suffix, image_type, bytes.clone());
                }
                state
                    .image_mem_cache
                    .insert(
                        cache_key.clone(),
                        MemCacheEntry {
                            bytes,
                            last_checked: Instant::now(),
                        },
                    )
                    .await;
            }
            Err(e) => {
                tracing::error!(error = %e, "background refresh failed");
            }
        }
        state.refresh_locks.invalidate(&cache_key);
    });
}

fn trigger_background_refresh(
    state: &AppState,
    cache_key: &str,
    cache_path: &std::path::Path,
    id_type: IdType,
    id_value: &str,
    cache_suffix: &str,
    settings: &RenderSettings,
    image_size: Option<ImageSize>,
) {
    let state2 = state.clone();
    let id_value = id_value.to_string();
    let settings = settings.clone();
    let cross_id = Some((id_type, cache_suffix.to_string()));
    spawn_background_refresh(state, cache_key, cache_path, cross_id, async move {
        let skip_ratings = settings.ratings_limit == 0;
        let (resolved, ratings_result, cross_ids) =
            resolve_with_ratings(&state2, id_type, &id_value, ResolvePreference::Series, skip_ratings).await?;
        if !skip_ratings {
            let id_key = format!("{}/{id_value}", id_type.as_str());
            let sources = ratings::available_sources_string(&ratings_result.badges);
            upsert_available_ratings_cached(&state2, &id_key, &sources, cross_ids.release_date.as_deref()).await;
        }
        let badges = ratings::apply_rating_preferences(ratings_result.badges, &settings.ratings_order, &settings.ratings_exclude, settings.ratings_limit);
        let (bytes, rd, _tier, cross_ids) =
            generate_poster_with_source(&state2, &resolved, badges, &cross_ids, &settings, image_size, FanartInput::Try).await?;
        Ok((bytes, rd, cache::ImageType::Poster, cross_ids))
    });
}

fn trigger_logo_backdrop_refresh(
    state: &AppState,
    cache_key: &str,
    cache_path: &std::path::Path,
    id_type: IdType,
    id_value: &str,
    cache_suffix: &str,
    settings: &RenderSettings,
    lb_kind: LogoBackdropKind,
    image_size: Option<ImageSize>,
) {
    let state2 = state.clone();
    let id_value = id_value.to_string();
    let settings = settings.clone();
    let cross_id = Some((id_type, cache_suffix.to_string()));
    spawn_background_refresh(state, cache_key, cache_path, cross_id, async move {
        let fanart = state2.fanart.as_ref();

        let kind: cache::ImageType = lb_kind.into();
        let lang = match kind {
            cache::ImageType::Backdrop => "",
            _ => &settings.lang,
        };
        // Logos/backdrops never use textless
        let textless = false;

        let type_ratings_limit = match lb_kind {
            LogoBackdropKind::Logo => settings.logo_ratings_limit,
            LogoBackdropKind::Backdrop => settings.backdrop_ratings_limit,
        };
        let skip_ratings = type_ratings_limit == 0;
        let (resolved, ratings_result, cross_ids) =
            resolve_with_ratings(&state2, id_type, &id_value, ResolvePreference::Series, skip_ratings).await?;
        if !skip_ratings {
            let id_key = format!("{}/{id_value}", id_type.as_str());
            let sources = ratings::available_sources_string(&ratings_result.badges);
            upsert_available_ratings_cached(&state2, &id_key, &sources, cross_ids.release_date.as_deref()).await;
        }
        let badges = ratings::apply_rating_preferences(ratings_result.badges, &settings.ratings_order, &settings.ratings_exclude, type_ratings_limit);

        let label = kind.label();
        let not_found = || AppError::IdNotFound(format!("no {label} available"));

        // Use the same primary/fallback pattern as the generation path
        let fanart_is_primary = settings.image_source.is_fanart() && fanart.is_some();
        let image_bytes = if fanart_is_primary {
            // Fanart primary → TMDB fallback
            let primary = if let Some(fc) = fanart {
                fetch_fanart_image(fc, &state2.tmdb, &state2.fanart_cache, &resolved, lang, textless, kind, &state2.config.cache_dir, state2.config.external_cache_only).await.found().map(|r| r.bytes)
            } else {
                None
            };
            match primary {
                Some(b) => b,
                None => try_tmdb_logo_backdrop(&state2, &resolved, kind, lang, textless, image_size)
                    .await
                    .ok_or_else(not_found)?,
            }
        } else {
            // TMDB primary → Fanart fallback
            let primary = try_tmdb_logo_backdrop(&state2, &resolved, kind, lang, textless, image_size).await;
            match primary {
                Some(b) => b,
                None => {
                    if let Some(fc) = fanart {
                        fetch_fanart_image(fc, &state2.tmdb, &state2.fanart_cache, &resolved, lang, textless, kind, &state2.config.cache_dir, state2.config.external_cache_only)
                            .await
                            .found()
                            .map(|r| r.bytes)
                            .ok_or_else(not_found)?
                    } else {
                        return Err(not_found());
                    }
                }
            }
        };

        let image_type: cache::ImageType = lb_kind.into();

        let params = LbRenderParams::from_settings(lb_kind, &settings);
        let resolved_size = resolve_image_size(image_size);
        let badge_size_factor = params.badge_size.scale_factor();
        let (target_width, badge_scale) = match lb_kind {
            LogoBackdropKind::Logo => (
                resolved_size.logo_target_width(),
                resolved_size.badge_scale(cache::ImageType::Logo) * badge_size_factor,
            ),
            LogoBackdropKind::Backdrop => (
                resolved_size.backdrop_target_width(),
                resolved_size.badge_scale(cache::ImageType::Backdrop) * badge_size_factor,
            ),
        };
        let bytes = match lb_kind {
            LogoBackdropKind::Logo => generate::generate_logo(image_bytes, badges, state2.font.clone(), params.badge_style, params.label_style, params.appearance, state2.render_semaphore.clone(), target_width, badge_scale).await?,
            LogoBackdropKind::Backdrop => generate::generate_backdrop(image_bytes, badges, state2.font.clone(), state2.config.image_quality, params.position, params.badge_style, params.label_style, params.appearance, params.badge_direction, state2.render_semaphore.clone(), target_width, badge_scale, params.badge_size, params.edge_inset_x, params.edge_inset_y).await?,
        };

        Ok((bytes, cross_ids.release_date.clone(), image_type, cross_ids))
    });
}

/// Fetch the base image for an episode and render rating badges on top.
///
/// Shared by `handle_episode_inner` (request path) and `trigger_episode_refresh`
/// (background stale-cache refresh) so that sizing, badge-scale, TMDB-fetch, and
/// render logic live in exactly one place.
async fn generate_episode(
    state: &AppState,
    resolved: &id::ResolvedId,
    badges: Vec<ratings::RatingBadge>,
    settings: &RenderSettings,
    image_size: Option<ImageSize>,
) -> Result<Vec<u8>, AppError> {
    let poster_path = resolved
        .poster_path
        .as_deref()
        .ok_or_else(|| AppError::IdNotFound(format!("no image available for episode (tmdb:{})", resolved.tmdb_id)))?;

    let resolved_size = resolve_image_size(image_size);
    let is_episode_still = resolved.episode.as_ref().map_or(false, |ep| ep.still_path.is_some());
    let target_width = if is_episode_still {
        resolved_size.episode_target_width()
    } else {
        resolved_size.poster_target_width()
    };
    let scale_image_type = if is_episode_still { cache::ImageType::Episode } else { cache::ImageType::Poster };
    let badge_scale = resolved_size.badge_scale(scale_image_type) * settings.episode_badge_size.scale_factor();
    let tmdb_size: Arc<str> = resolved_size.tmdb_size().into();

    let image_bytes = if state.config.external_cache_only {
        state.tmdb.fetch_poster_bytes(poster_path, &tmdb_size).await?
    } else {
        let poster_cache = cache::base_poster_path(&state.config.cache_dir, poster_path, &tmdb_size)?;
        if let Some(entry) = cache::read(&poster_cache, state.config.image_stale_secs).await {
            entry.bytes
        } else {
            let bytes = state.tmdb.fetch_poster_bytes(poster_path, &tmdb_size).await?;
            cache::write(&poster_cache, &bytes).await?;
            bytes
        }
    };

    let font = state.font.clone();
    let quality = state.config.image_quality;
    let position = settings.episode_position;
    let badge_style = settings.episode_badge_style;
    let label_style = settings.episode_label_style;
    let badge_appearance = settings.episode_appearance();
    let badge_direction = settings.episode_badge_direction;
    let episode_badge_size = settings.episode_badge_size;
    let blur = settings.episode_blur;
    let render_semaphore = state.render_semaphore.clone();

    let _permit = render_semaphore.acquire().await
        .map_err(|_| AppError::Other("render queue closed".into()))?;
    let rendered = tokio::task::spawn_blocking(move || {
        generate::render_episode_sync(&image_bytes, &badges, &font, quality, position, badge_style, label_style, badge_appearance, badge_direction, target_width, badge_scale, episode_badge_size, blur)
    })
    .await
    .map_err(|e| AppError::Other(e.to_string()))??;

    Ok(rendered)
}

fn trigger_episode_refresh(
    state: &AppState,
    cache_key: &str,
    cache_path: &std::path::Path,
    id_type: IdType,
    id_value: &str,
    cache_suffix: &str,
    settings: &RenderSettings,
    image_size: Option<ImageSize>,
) {
    let state2 = state.clone();
    let id_value = id_value.to_string();
    let settings = settings.clone();
    let cross_id = Some((id_type, cache_suffix.to_string()));
    spawn_background_refresh(state, cache_key, cache_path, cross_id, async move {
        let skip_ratings = settings.episode_ratings_limit == 0;
        let (resolved, ratings_result, cross_ids) =
            resolve_with_ratings(&state2, id_type, &id_value, ResolvePreference::Episode, skip_ratings).await?;
        if !skip_ratings {
            let id_key = format!("{}/{id_value}", id_type.as_str());
            let sources = ratings::available_sources_string(&ratings_result.badges);
            upsert_available_ratings_cached(&state2, &id_key, &sources, cross_ids.release_date.as_deref()).await;
        }
        let badges = ratings::apply_rating_preferences(ratings_result.badges, &settings.ratings_order, &settings.ratings_exclude, settings.episode_ratings_limit);
        let bytes = generate_episode(&state2, &resolved, badges, &settings, image_size).await?;

        Ok((bytes, cross_ids.release_date.clone(), cache::ImageType::Episode, cross_ids))
    });
}

/// What happened to the fanart.tv attempt during a poster generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FanartOutcome {
    /// Fanart wasn't tried (already tried by the caller, no client, or another
    /// source won first).
    NotAttempted,
    /// Fanart art was used, from this tier.
    Found(PosterMatch),
    /// Fanart answered but has no matching art.
    NoArt,
    /// Fanart was unreachable, or the asset download failed / timed out.
    Failed,
}

/// How [`generate_poster_with_source`] should source fanart art.
enum FanartInput {
    /// Fetch from fanart.tv when the fallback chain reaches it.
    Try,
    /// Don't contact fanart (already tried, known missing, or recently failed).
    Skip,
    /// The caller already fetched it (so it could record the outcome first).
    Prefetched(FanartFetch),
}

impl FanartInput {
    /// The fanart fetch result for this generation; `None` = not attempted.
    async fn resolve(
        self,
        state: &AppState,
        resolved: &id::ResolvedId,
        settings: &RenderSettings,
        kind: cache::ImageType,
    ) -> Option<FanartFetch> {
        match self {
            FanartInput::Skip => None,
            FanartInput::Prefetched(f) => Some(f),
            FanartInput::Try => Some(fetch_fanart_poster(state, resolved, settings, kind).await?),
        }
    }
}

/// Fetch the fanart poster (`kind` = `Poster`) or season poster (`Season`) for
/// these settings; `None` when no fanart client.
async fn fetch_fanart_poster(
    state: &AppState,
    resolved: &id::ResolvedId,
    settings: &RenderSettings,
    kind: cache::ImageType,
) -> Option<FanartFetch> {
    let fanart = state.fanart.as_ref()?;
    Some(
        fetch_fanart_image(
            fanart,
            &state.tmdb,
            &state.fanart_cache,
            resolved,
            &settings.lang,
            settings.textless,
            kind,
            &state.config.cache_dir,
            state.config.external_cache_only,
        )
        .await,
    )
}

/// Returns (poster_bytes, release_date, fanart_outcome, cross_id_info)
///
/// Accepts pre-fetched `ResolvedId`, badges, and `CrossIdInfo` so that callers
/// who already resolved/fetched ratings (for cache key construction) don't
/// duplicate that work.
async fn generate_poster_with_source(
    state: &AppState,
    resolved: &id::ResolvedId,
    badges: Vec<ratings::RatingBadge>,
    cross_ids: &CrossIdInfo,
    settings: &RenderSettings,
    image_size: Option<ImageSize>,
    fanart: FanartInput,
) -> Result<(Vec<u8>, Option<String>, FanartOutcome, CrossIdInfo), AppError> {
    let default_poster_path = resolved
        .poster_path
        .as_deref()
        .ok_or_else(|| {
            let id_desc = resolved.imdb_id.as_deref()
                .unwrap_or_else(|| "unknown");
            AppError::IdNotFound(format!("no poster available for {id_desc} / tmdb:{} (TMDB has no poster_path)", resolved.tmdb_id))
        })?;

    // Unified fallback chain for posters:
    //   TMDB preferred: TMDB(lang) → Fanart(lang) → TMDB(default)
    //   Fanart preferred: Fanart(lang) → TMDB(lang) → TMDB(default)
    // The default case (lang=en, textless=false) skips lang-specific lookups
    // entirely — `resolved.poster_path` is already the TMDB(default).
    let is_default = &*settings.lang == "en" && !settings.textless;

    let (lang_poster_path, fanart_fetch) = if settings.image_source.is_fanart() {
        // Fanart(lang) → TMDB(lang) → TMDB(default)
        let fr = fanart.resolve(state, resolved, settings, cache::ImageType::Poster).await;
        let fanart_found = matches!(fr, Some(FanartFetch::Found(_)));
        let tp = if !fanart_found && !is_default {
            resolve_tmdb_poster_path(state, resolved, &settings.lang, settings.textless).await
        } else {
            None
        };
        (tp, fr)
    } else {
        // TMDB(lang) → Fanart(lang) → TMDB(default)
        let tp = if !is_default {
            resolve_tmdb_poster_path(state, resolved, &settings.lang, settings.textless).await
        } else {
            None
        };
        let fr = if tp.is_none() && !is_default {
            fanart.resolve(state, resolved, settings, cache::ImageType::Poster).await
        } else {
            None
        };
        (tp, fr)
    };
    // When both None → poster_path = default_poster_path → generate_poster fetches TMDB(default)
    let poster_path = lang_poster_path.as_deref().unwrap_or(default_poster_path);
    let (fanart_outcome, fanart_bytes) = match fanart_fetch {
        None => (FanartOutcome::NotAttempted, None),
        Some(FanartFetch::Found(r)) => (FanartOutcome::Found(r.match_tier), Some(r.bytes)),
        Some(FanartFetch::NoArt) => (FanartOutcome::NoArt, None),
        Some(FanartFetch::Failed) => (FanartOutcome::Failed, None),
    };

    let resolved_size = resolve_image_size(image_size);
    let target_width = resolved_size.poster_target_width();
    let badge_scale = resolved_size.badge_scale(cache::ImageType::Poster) * settings.poster_badge_size.scale_factor();
    let tmdb_size: Arc<str> = resolved_size.tmdb_size().into();

    let bytes = generate::generate_poster(generate::ImageParams {
        poster_path,
        badges: &badges,
        tmdb: &state.tmdb,
        font: &state.font,
        quality: state.config.image_quality,
        cache_dir: &state.config.cache_dir,
        image_stale_secs: state.config.image_stale_secs,
        poster_bytes_override: fanart_bytes,
        poster_position: settings.poster_position,
        badge_style: settings.poster_badge_style,
        label_style: settings.poster_label_style,
        badge_appearance: settings.poster_appearance(),
        badge_direction: settings.poster_badge_direction,
        poster_badge_split: settings.poster_badge_split,
        poster_fit: settings.poster_fit,
        render_semaphore: state.render_semaphore.clone(),
        target_width,
        badge_scale,
        badge_size: settings.poster_badge_size,
        tmdb_size,
        external_cache_only: state.config.external_cache_only,
    })
    .await?;

    Ok((bytes, cross_ids.release_date.clone(), fanart_outcome, cross_ids.clone()))
}

/// Result of a fanart poster fetch, indicating what tier matched.
struct FanartResult {
    bytes: Vec<u8>,
    match_tier: PosterMatch,
}

/// Outcome of [`fetch_fanart_image`]. "No art" and "failed" are distinct so a
/// transient outage isn't negative-cached as if the title had no fanart.
enum FanartFetch {
    Found(FanartResult),
    /// Fanart has nothing matching this kind/lang/textless, or the series has
    /// no TVDB id so fanart can't be asked at all.
    NoArt,
    /// Metadata request, asset download, or the TMDB lookup of the series'
    /// TVDB id failed (error / timeout).
    Failed,
}

impl FanartFetch {
    fn found(self) -> Option<FanartResult> {
        match self {
            FanartFetch::Found(r) => Some(r),
            FanartFetch::NoArt | FanartFetch::Failed => None,
        }
    }
}

/// Look up a series' TVDB id via TMDB's external_ids. `Ok(None)` means TMDB
/// answered and the series has no TVDB id; `Err` means the lookup itself failed.
async fn resolve_tvdb_id(
    tmdb: &crate::services::tmdb::TmdbClient,
    tmdb_id: u64,
) -> Result<Option<u64>, AppError> {
    #[derive(serde::Deserialize)]
    struct TvExternalIds {
        tvdb_id: Option<u64>,
    }
    #[derive(serde::Deserialize)]
    struct TvExtIds {
        external_ids: Option<TvExternalIds>,
    }
    let ext: TvExtIds = tmdb
        .get(
            &format!("/tv/{tmdb_id}"),
            &[("append_to_response", "external_ids")],
        )
        .await?;
    Ok(ext.external_ids.and_then(|e| e.tvdb_id))
}

/// Fetch all fanart images (cached) and return the appropriate list for the given kind.
///
/// `Ok(None)` when a series has no TVDB id: fanart.tv keys TV art by TVDB id, so
/// it can't have art for the title (querying with the TMDB id would return
/// another show's art). `Err` (already logged) when fanart, or the TVDB id
/// lookup, failed.
async fn fetch_fanart_images(
    fanart: &FanartClient,
    tmdb: &crate::services::tmdb::TmdbClient,
    cache: &moka::future::Cache<String, Arc<FanartImages>>,
    resolved: &id::ResolvedId,
) -> Result<Option<Arc<FanartImages>>, ()> {
    let (cache_key, images_result) = match resolved.media_type {
        MediaType::Movie => {
            let key = format!("movie:{}", resolved.tmdb_id);
            let fanart = fanart.clone();
            let tmdb_id = resolved.tmdb_id;
            let images = cache
                .try_get_with(key.clone(), async move {
                    let imgs = fanart.get_movie_images(tmdb_id).await?;
                    Ok::<_, AppError>(Arc::new(imgs))
                })
                .await;
            (key, images)
        }
        // Episode included for exhaustiveness — episodes use `handle_episode_inner`
        // which does not call fanart functions. Seasons share the TV endpoint
        // (keyed by tvdb/tmdb show id) and filter to per-season posters later.
        MediaType::Tv | MediaType::Episode | MediaType::Season => {
            let tv_id = match resolved.tvdb_id {
                Some(id) => id,
                None => match resolve_tvdb_id(tmdb, resolved.tmdb_id).await {
                    Ok(Some(id)) => id,
                    Ok(None) => {
                        tracing::debug!(
                            tmdb_id = resolved.tmdb_id,
                            "series has no TVDB id, skipping fanart"
                        );
                        return Ok(None);
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, tmdb_id = resolved.tmdb_id, "failed to resolve TVDB id for fanart");
                        return Err(());
                    }
                },
            };
            let key = format!("tv:{tv_id}");
            let fanart = fanart.clone();
            let images = cache
                .try_get_with(key.clone(), async move {
                    let imgs = fanart.get_tv_images(tv_id).await?;
                    Ok::<_, AppError>(Arc::new(imgs))
                })
                .await;
            (key, images)
        }
    };

    match images_result {
        Ok(imgs) => Ok(Some(imgs)),
        Err(e) => {
            tracing::warn!(error = %e, key = %cache_key, "failed to fetch fanart images");
            Err(())
        }
    }
}

fn select_images_for_kind(images: &FanartImages, kind: cache::ImageType) -> &[FanartPoster] {
    match kind {
        // Episode included for exhaustiveness — episodes don't use fanart.
        // Season included for exhaustiveness — seasons are filtered per-season in
        // fetch_fanart_image, so this arm is never used for real season selection.
        cache::ImageType::Poster | cache::ImageType::Episode | cache::ImageType::Season => &images.posters,
        cache::ImageType::Logo => &images.logos,
        cache::ImageType::Backdrop => &images.backdrops,
    }
}

async fn fetch_fanart_image(
    fanart: &FanartClient,
    tmdb: &crate::services::tmdb::TmdbClient,
    cache: &moka::future::Cache<String, Arc<FanartImages>>,
    resolved: &id::ResolvedId,
    lang: &str,
    textless: bool,
    kind: cache::ImageType,
    cache_dir: &str,
    external_cache_only: bool,
) -> FanartFetch {
    let images = match fetch_fanart_images(fanart, tmdb, cache, resolved).await {
        Ok(Some(images)) => images,
        // No TVDB id → fanart can't have art for it: "no art", not a failure.
        Ok(None) => return FanartFetch::NoArt,
        Err(()) => return FanartFetch::Failed,
    };

    // Seasons select from per-season posters (with "all" fallback) rather than
    // the show-level poster list. The owned Vec must outlive the borrowed
    // `selected`, so clone the chosen poster and drop the Vec before use.
    let selected = if kind == cache::ImageType::Season {
        let Some(season_number) = resolved.season.as_ref().map(|s| s.season_number) else {
            return FanartFetch::NoArt;
        };
        let season_candidates = images.season_posters_for(season_number);
        FanartClient::select_image(&season_candidates, lang, textless)
            .map(|(selected, match_tier)| (selected.url.clone(), selected.id.clone(), match_tier))
    } else {
        let candidates = select_images_for_kind(&images, kind);
        FanartClient::select_image(candidates, lang, textless)
            .map(|(selected, match_tier)| (selected.url.clone(), selected.id.clone(), match_tier))
    };
    let Some((url, fanart_id, match_tier)) = selected else {
        return FanartFetch::NoArt;
    };

    // Try to serve from base fanart cache
    let ext = kind.ext();
    let Ok(base_path) = cache::base_fanart_path(cache_dir, &fanart_id, ext) else {
        // Unusable asset id — treat like no art rather than retrying it.
        return FanartFetch::NoArt;
    };

    let bytes = match cache::read(&base_path, 0).await {
        Some(entry) => entry.bytes,
        None => {
            let start = Instant::now();
            match fanart.fetch_poster_bytes(&url).await {
                Ok(fresh) => {
                    tracing::debug!(
                        url = %url,
                        bytes = fresh.len(),
                        download_ms = start.elapsed().as_millis() as u64,
                        "downloaded fanart image"
                    );
                    if !external_cache_only {
                        let _ = cache::write(&base_path, &fresh).await;
                    }
                    fresh
                }
                Err(e) => {
                    let permanent = crate::services::image_download::is_permanent_error(&e);
                    tracing::warn!(
                        error = %e,
                        url = %url,
                        permanent,
                        download_ms = start.elapsed().as_millis() as u64,
                        "failed to download fanart image"
                    );
                    // A dead asset URL (404/410/403…) won't come back in minutes:
                    // treat it as "no art" (long negative) rather than a transient
                    // failure (short negative).
                    return if permanent { FanartFetch::NoArt } else { FanartFetch::Failed };
                }
            }
        }
    };

    FanartFetch::Found(FanartResult { bytes, match_tier })
}

pub fn image_response(bytes: Bytes, content_type: &'static str) -> Response {
    (
        [
            (header::CONTENT_TYPE, content_type),
            (
                header::CACHE_CONTROL,
                "public, max-age=3600, stale-while-revalidate=86400",
            ),
        ],
        bytes,
    )
        .into_response()
}


/// Build a cache key variant for TMDB poster language/textless combinations.
///
/// The default case (`lang=en, textless=false`) returns an empty string for
/// backward compatibility — existing cache keys are unchanged.
fn tmdb_poster_variant(lang: &str, textless: bool) -> String {
    match (lang == "en", textless) {
        (true, false)  => String::new(),
        (true, true)   => "_t_tl".into(),
        (false, false) => format!("_t_{lang}"),
        (false, true)  => format!("_t_{lang}_tl"),
    }
}

/// Season variant token: the `_s` kind prefix followed by the TMDB
/// language/textless variant. Every season cache value carries the prefix (even
/// the default `lang=en` case) so a season render can never share a cache key —
/// in `image_mem_cache`, `image_inflight`, `image_meta` or on disk — with a
/// poster render of the same `season-…` id.
fn season_variant(lang: &str, textless: bool) -> String {
    format!("{}{}", cache::ImageType::Season.kind_prefix(), tmdb_poster_variant(lang, textless))
}

/// Fetch TMDB images metadata (cached) and select the best candidate for the
/// given image type, language, and textless preference.
async fn get_tmdb_images_cached(
    state: &AppState,
    resolved: &id::ResolvedId,
    lang: &str,
) -> Option<std::sync::Arc<crate::services::tmdb::TmdbImagesResponse>> {
    // Seasons resolve language/textless posters from the season's own TMDB
    // image list (`/tv/{show}/season/{n}/images`), not the show's — otherwise a
    // `?lang=de` season request would silently render the series poster.
    if let (MediaType::Season, Some(season)) = (resolved.media_type, resolved.season.as_ref()) {
        let cache_key = format!("season:{}:{}:{}", season.show_tmdb_id, season.season_number, lang_base(lang));
        let tmdb = state.tmdb.clone();
        let show_id = season.show_tmdb_id;
        let season_number = season.season_number;
        let lang_owned = lang.to_string();
        return match state
            .tmdb_images_cache
            .try_get_with(cache_key, async move {
                let imgs = tmdb.get_season_images(show_id, season_number, &lang_owned).await?;
                Ok::<_, AppError>(std::sync::Arc::new(imgs))
            })
            .await
        {
            Ok(imgs) => Some(imgs),
            Err(e) => {
                tracing::warn!(show_id, season_number, %e, "TMDB season images API request failed");
                None
            }
        };
    }
    let media_type_str = match resolved.media_type {
        MediaType::Movie => "movie",
        // Episode included for exhaustiveness — episodes are served by
        // `handle_episode_inner`, which does not use TMDB images API lookups.
        // A Season without `season` info (never produced by the resolver) falls
        // back to the show's images.
        MediaType::Tv | MediaType::Episode | MediaType::Season => "tv",
    };
    let cache_key = format!("{}:{}:{}", media_type_str, resolved.tmdb_id, lang_base(lang));
    let tmdb = state.tmdb.clone();
    let tmdb_id = resolved.tmdb_id;
    let lang_owned = lang.to_string();
    let mt = media_type_str.to_string();
    match state
        .tmdb_images_cache
        .try_get_with(cache_key, async move {
            let imgs = tmdb.get_images(&mt, tmdb_id, &lang_owned).await?;
            Ok::<_, AppError>(std::sync::Arc::new(imgs))
        })
        .await
    {
        Ok(imgs) => Some(imgs),
        Err(e) => {
            tracing::warn!(tmdb_id = resolved.tmdb_id, %e, "TMDB images API request failed");
            None
        }
    }
}

/// Try to resolve a language-specific poster path via TMDB's images API.
///
/// Returns `Some(file_path)` on hit, `None` on miss (caller falls back to
/// `resolved.poster_path`).
async fn resolve_tmdb_poster_path(
    state: &AppState,
    resolved: &id::ResolvedId,
    lang: &str,
    textless: bool,
) -> Option<String> {
    let tmdb_images = get_tmdb_images_cached(state, resolved, lang).await?;
    let selected = crate::services::tmdb::TmdbClient::select_poster(&tmdb_images.posters, lang, textless)?;
    Some(selected.file_path.clone())
}

/// Try to fetch a logo or backdrop image from TMDB's images API.
/// Returns `Some(bytes)` on success, `None` on miss. An image in a format we
/// can't decode counts as a miss, so the caller falls back to another source.
async fn try_tmdb_logo_backdrop(
    state: &AppState,
    resolved: &id::ResolvedId,
    kind: cache::ImageType,
    lang: &str,
    textless: bool,
    image_size: Option<ImageSize>,
) -> Option<Vec<u8>> {
    let tmdb_images = get_tmdb_images_cached(state, resolved, lang).await?;
    let candidates = match kind {
        cache::ImageType::Logo => &tmdb_images.logos,
        cache::ImageType::Backdrop => &tmdb_images.backdrops,
        // Episode/Season included for exhaustiveness — neither uses this helper.
        cache::ImageType::Poster | cache::ImageType::Episode | cache::ImageType::Season => &tmdb_images.posters,
    };
    let selected = crate::services::tmdb::TmdbClient::select_image(candidates, lang, textless)?;
    let size = resolve_image_size(image_size).tmdb_size();
    let bytes = state.tmdb.fetch_image_bytes(&selected.file_path, size).await.ok()?;
    if !image::guess_format(&bytes).is_ok_and(|f| f.reading_enabled()) {
        tracing::warn!(file_path = %selected.file_path, "TMDB image is not in a supported format, skipping");
        return None;
    }
    Some(bytes)
}

/// Try to fetch an image from fanart.tv, updating negative caches on miss.
/// Returns `Some(bytes)` on hit, `None` on miss. "No art" is recorded in the
/// long-lived `fanart_negative`; a failure (outage, stalled download) only in the
/// short-lived `fanart_failed`, so it isn't mistaken for missing art.
async fn try_fanart_with_negative_cache(
    fanart_client: &FanartClient,
    state: &AppState,
    resolved: &id::ResolvedId,
    lang: &str,
    textless: bool,
    kind: cache::ImageType,
    neg_textless_key: &str,
    neg_lang_key: &str,
    failure_key: &str,
) -> Option<Vec<u8>> {
    let result = fetch_fanart_image(
        fanart_client,
        &state.tmdb,
        &state.fanart_cache,
        resolved,
        lang,
        textless,
        kind,
        &state.config.cache_dir,
        state.config.external_cache_only,
    ).await;
    match result {
        FanartFetch::Found(r) => {
            if textless && r.match_tier == PosterMatch::Language {
                state.fanart_negative.insert(neg_textless_key.to_string(), ()).await;
            }
            Some(r.bytes)
        }
        FanartFetch::NoArt => {
            if textless {
                state.fanart_negative.insert(neg_textless_key.to_string(), ()).await;
            }
            state.fanart_negative.insert(neg_lang_key.to_string(), ()).await;
            None
        }
        FanartFetch::Failed => {
            state.fanart_failed.insert(failure_key.to_string(), ()).await;
            None
        }
    }
}

/// Returns (poster_bytes, release_date, fanart_outcome, cross_id_info) for a season.
///
/// Mirrors `generate_poster_with_source` but renders 2:3 season posters using
/// the `season_*` render settings and a season-scoped fanart fetch (so the
/// per-season filter in `fetch_fanart_image` applies).
async fn generate_season_with_source(
    state: &AppState,
    resolved: &id::ResolvedId,
    badges: Vec<ratings::RatingBadge>,
    cross_ids: &CrossIdInfo,
    settings: &RenderSettings,
    image_size: Option<ImageSize>,
    fanart: FanartInput,
) -> Result<(Vec<u8>, Option<String>, FanartOutcome, CrossIdInfo), AppError> {
    let default_poster_path = resolved
        .poster_path
        .as_deref()
        .ok_or_else(|| {
            let id_desc = resolved.imdb_id.as_deref().unwrap_or("unknown");
            AppError::IdNotFound(format!("no poster available for {id_desc} / tmdb:{} (TMDB has no season or series poster_path)", resolved.tmdb_id))
        })?;

    // Unified fallback chain (same as posters):
    //   TMDB preferred: TMDB(lang) → Fanart(lang) → TMDB(default)
    //   Fanart preferred: Fanart(lang) → TMDB(lang) → TMDB(default)
    // The default case (lang=en, textless=false) skips lang-specific lookups —
    // `resolved.poster_path` is already the TMDB(default) season/series poster.
    let is_default = &*settings.lang == "en" && !settings.textless;

    let (lang_poster_path, fanart_fetch) = if settings.image_source.is_fanart() {
        // Fanart(lang) → TMDB(lang) → TMDB(default)
        let fr = fanart.resolve(state, resolved, settings, cache::ImageType::Season).await;
        let fanart_found = matches!(fr, Some(FanartFetch::Found(_)));
        let tp = if !fanart_found && !is_default {
            resolve_tmdb_poster_path(state, resolved, &settings.lang, settings.textless).await
        } else {
            None
        };
        (tp, fr)
    } else {
        // TMDB(lang) → Fanart(lang) → TMDB(default)
        let tp = if !is_default {
            resolve_tmdb_poster_path(state, resolved, &settings.lang, settings.textless).await
        } else {
            None
        };
        let fr = if tp.is_none() && !is_default {
            fanart.resolve(state, resolved, settings, cache::ImageType::Season).await
        } else {
            None
        };
        (tp, fr)
    };
    let poster_path = lang_poster_path.as_deref().unwrap_or(default_poster_path);
    let (fanart_outcome, fanart_bytes) = match fanart_fetch {
        None => (FanartOutcome::NotAttempted, None),
        Some(FanartFetch::Found(r)) => (FanartOutcome::Found(r.match_tier), Some(r.bytes)),
        Some(FanartFetch::NoArt) => (FanartOutcome::NoArt, None),
        Some(FanartFetch::Failed) => (FanartOutcome::Failed, None),
    };

    let resolved_size = resolve_image_size(image_size);
    let target_width = resolved_size.poster_target_width();
    let badge_scale = resolved_size.badge_scale(cache::ImageType::Season) * settings.season_badge_size.scale_factor();
    let tmdb_size: Arc<str> = resolved_size.tmdb_size().into();

    let bytes = generate::generate_poster(generate::ImageParams {
        poster_path,
        badges: &badges,
        tmdb: &state.tmdb,
        font: &state.font,
        quality: state.config.image_quality,
        cache_dir: &state.config.cache_dir,
        image_stale_secs: state.config.image_stale_secs,
        poster_bytes_override: fanart_bytes,
        poster_position: settings.season_position,
        badge_style: settings.season_badge_style,
        label_style: settings.season_label_style,
        badge_appearance: settings.season_appearance(),
        badge_direction: settings.season_badge_direction,
        // Seasons have no split/fit columns. Use fixed values matching the season
        // cache key (which omits these tokens) so output stays consistent.
        poster_badge_split: false,
        poster_fit: crate::services::db::default_poster_fit(),
        render_semaphore: state.render_semaphore.clone(),
        target_width,
        badge_scale,
        badge_size: settings.season_badge_size,
        tmdb_size,
        external_cache_only: state.config.external_cache_only,
    })
    .await?;

    Ok((bytes, cross_ids.release_date.clone(), fanart_outcome, cross_ids.clone()))
}

/// Background stale-cache refresh for season posters. Mirrors
/// `trigger_background_refresh` (the poster one) so the refreshed bytes match
/// the live path: `generate_season_with_source` handles fanart-or-tmdb internally.
fn trigger_season_refresh(
    state: &AppState,
    cache_key: &str,
    cache_path: &std::path::Path,
    id_type: IdType,
    id_value: &str,
    cache_suffix: &str,
    settings: &RenderSettings,
    image_size: Option<ImageSize>,
) {
    let state2 = state.clone();
    let id_value = id_value.to_string();
    let settings = settings.clone();
    let cross_id = Some((id_type, cache_suffix.to_string()));
    spawn_background_refresh(state, cache_key, cache_path, cross_id, async move {
        let skip_ratings = settings.season_ratings_limit == 0;
        let (resolved, ratings_result, cross_ids) =
            resolve_with_ratings(&state2, id_type, &id_value, ResolvePreference::Season, skip_ratings).await?;
        if !skip_ratings {
            let id_key = format!("{}/{id_value}", id_type.as_str());
            let sources = ratings::available_sources_string(&ratings_result.badges);
            upsert_available_ratings_cached(&state2, &id_key, &sources, cross_ids.release_date.as_deref()).await;
        }
        let badges = ratings::apply_rating_preferences(ratings_result.badges, &settings.ratings_order, &settings.ratings_exclude, settings.season_ratings_limit);
        let (bytes, rd, _tier, cross_ids) =
            generate_season_with_source(&state2, &resolved, badges, &cross_ids, &settings, image_size, FanartInput::Try).await?;
        Ok((bytes, rd, cache::ImageType::Season, cross_ids))
    });
}

/// Serve a season poster with season-specific settings. Mirrors `handle_inner`
/// (the poster handler) but uses `cache::ImageType::Season`, the `season_*`
/// render settings, and rejects non-season ids.
pub async fn handle_season_inner(
    state: &AppState,
    id_type_str: &str,
    id_value_jpg: &str,
    mut settings: RenderSettings,
    image_size: Option<ImageSize>,
) -> Result<(Bytes, Option<String>), AppError> {
    let request_start = Instant::now();
    let id_type = IdType::parse(id_type_str)?;
    let id_value = id_value_jpg.strip_suffix(".jpg").unwrap_or(id_value_jpg);

    cache::validate_id_value(id_value)?;

    // Resolve "default" badge direction and style early, before cache key construction
    settings.season_badge_direction = settings.season_badge_direction.resolve(settings.season_position);
    settings.season_badge_style = settings.season_badge_style.resolve(settings.season_badge_direction);

    // Without a fanart client the fanart path can only ever fall back to TMDB,
    // so treat it as a TMDB request (same cache key) and keep the fast path.
    let use_fanart = settings.image_source.is_fanart() && state.fanart.is_some();
    let id_key = format!("{id_type_str}/{id_value}");
    let variant = season_variant(&settings.lang, settings.textless);

    // Fast path (non-fanart): reconstruct the cache key from SQLite-stored
    // available sources, avoiding external API calls on cache hits.
    if !use_fanart {
        let fast_path_start = Instant::now();
        let fast_path_available = if settings.season_ratings_limit == 0 {
            Some(String::new())
        } else {
            read_available_ratings_cached(state, &id_key).await
        };
        if let Some(available) = fast_path_available {
            let available_ratings_ms = fast_path_start.elapsed().as_millis() as u64;
            let ratings_suffix = ratings::badges_suffix_from_available(&available, &settings.ratings_order, &settings.ratings_exclude, settings.season_ratings_limit);
            let suffix = settings_cache_suffix_with_ratings(&settings, cache::ImageType::Season, image_size, &ratings_suffix);
            let cache_value = format!("{id_value}{variant}{suffix}");
            let cache_path = cache::typed_cache_path(&state.config.cache_dir, cache::ImageType::Season, id_type_str, &cache_value)?;
            let cache_key = format!("{id_type_str}/{cache_value}");

            // The cross-id / refresh suffix includes the variant: season keys always
            // carry the `_s` prefix, so alternates must be written in the same shape.
            let cache_suffix: Arc<str> = format!("{variant}{suffix}").into();
            {
                let id_value = id_value.to_string();
                let cache_suffix = cache_suffix.clone();
                let settings = settings.clone();
                let cache_check_start = Instant::now();
                if let Some(bytes) = check_caches(state, &cache_key, &cache_path, |s, k, p| {
                    trigger_season_refresh(s, k, p, id_type, &id_value, &cache_suffix, &settings, image_size);
                }).await? {
                    let cache_check_ms = cache_check_start.elapsed().as_millis() as u64;
                    let release_date = cache::read_meta_db(&state.db, &cache_key).await;
                    let total_ms = request_start.elapsed().as_millis() as u64;
                    if total_ms > SLOW_REQUEST_MS {
                        tracing::warn!(
                            id = %id_key,
                            total_ms,
                            available_ratings_ms,
                            cache_check_ms,
                            "slow season request (fast path hit)"
                        );
                    }
                    return Ok((bytes, release_date));
                }
            }
        }
    }

    // Slow path: resolve ID and fetch ratings. No episode uplift — seasons must
    // stay seasons.
    let slow_path_start = Instant::now();
    let resolve_start = Instant::now();
    let skip_ratings = settings.season_ratings_limit == 0;
    let (resolved, ratings_result, cross_ids) =
        resolve_with_ratings(state, id_type, id_value, ResolvePreference::Season, skip_ratings).await?;
    let resolve_ms = resolve_start.elapsed().as_millis() as u64;

    // The season endpoint only serves seasons.
    if resolved.media_type != MediaType::Season {
        return Err(AppError::BadRequest("season endpoint requires a season-… id".into()));
    }

    // Persist available sources for future fast-path lookups.
    if !skip_ratings {
        let sources = ratings::available_sources_string(&ratings_result.badges);
        upsert_available_ratings_cached(state, &id_key, &sources, cross_ids.release_date.as_deref()).await;
    }

    // Fanart-preferred requests are served by `try_fanart_path`, exactly as for
    // posters: cached fanart render → cached fallback render (fanart retried in
    // the background) → fresh render. A generation error falls through to the
    // TMDB cache check below but doesn't re-render.
    let mut fanart_gen_error: Option<AppError> = None;
    if use_fanart {
        let fanart_start = Instant::now();
        match try_fanart_path(state, cache::ImageType::Season, id_type_str, id_value, id_type, &resolved, &ratings_result, &cross_ids, &settings, image_size).await? {
            FanartPath::Served(bytes, outcome) => {
                let total_ms = request_start.elapsed().as_millis() as u64;
                if total_ms > SLOW_REQUEST_MS {
                    tracing::warn!(
                        id = %id_key,
                        total_ms,
                        resolve_ms,
                        fanart_ms = fanart_start.elapsed().as_millis() as u64,
                        outcome = outcome.as_str(),
                        "slow season request (fanart path)"
                    );
                }
                return Ok((bytes, cross_ids.release_date));
            }
            FanartPath::GenerationFailed(e) => fanart_gen_error = Some(e),
        }
    }

    let settings = &settings;

    let badges = ratings::apply_rating_preferences(ratings_result.badges, &settings.ratings_order, &settings.ratings_exclude, settings.season_ratings_limit);
    let ratings_suffix = ratings::badges_cache_suffix(&badges);

    let suffix = settings_cache_suffix_with_ratings(settings, cache::ImageType::Season, image_size, &ratings_suffix);
    let cache_value = format!("{id_value}{variant}{suffix}");
    let cache_path = cache::typed_cache_path(&state.config.cache_dir, cache::ImageType::Season, id_type_str, &cache_value)?;
    let cache_key = format!("{id_type_str}/{cache_value}");

    // See the fast path: the cross-id / refresh suffix carries the `_s` variant.
    let cache_suffix: Arc<str> = format!("{variant}{suffix}").into();
    let release_date = cross_ids.release_date.clone();
    {
        let id_type = id_type;
        let id_value = id_value.to_string();
        let cache_suffix = cache_suffix.clone();
        let settings = settings.clone();
        let slow_cache_check_start = Instant::now();
        if let Some(bytes) = check_caches(state, &cache_key, &cache_path, |s, k, p| {
            trigger_season_refresh(s, k, p, id_type, &id_value, &cache_suffix, &settings, image_size);
        }).await? {
            let total_ms = request_start.elapsed().as_millis() as u64;
            if total_ms > SLOW_REQUEST_MS {
                tracing::warn!(
                    id = %id_key,
                    total_ms,
                    resolve_ms,
                    cache_check_ms = slow_cache_check_start.elapsed().as_millis() as u64,
                    "slow season request (slow path cache hit)"
                );
            }
            return Ok((bytes, release_date));
        }
    }

    if let Some(e) = fanart_gen_error {
        return Err(e);
    }

    // Request coalescing — concurrent requests for the same season share one generation
    let generate_start = Instant::now();
    let state2 = state.clone();
    let cache_key2 = cache_key.clone();
    let cache_path2 = cache_path.clone();
    let settings2 = settings.clone();
    let bytes: Bytes = state
        .image_inflight
        .try_get_with(cache_key.clone(), async move {
            let (rendered, rd, _used_fanart, gen_cross_ids) =
                generate_season_with_source(&state2, &resolved, badges, &cross_ids, &settings2, image_size, if use_fanart { FanartInput::Skip } else { FanartInput::Try }).await?;
            let bytes = post_render_cache(&state2, rendered, &cache_path2, &cache_key2, rd.as_deref(), cache::ImageType::Season, gen_cross_ids, id_type, cache_suffix.to_string()).await;
            Ok::<_, AppError>(bytes)
        })
        .await
        .map_err(AppError::from_cached)?;

    let total_ms = request_start.elapsed().as_millis() as u64;
    if total_ms > SLOW_REQUEST_MS {
        tracing::warn!(
            id = %id_key,
            total_ms,
            resolve_ms,
            generate_ms = generate_start.elapsed().as_millis() as u64,
            slow_path_ms = slow_path_start.elapsed().as_millis() as u64,
            "slow season request (generated)"
        );
    }

    state
        .image_mem_cache
        .insert(
            cache_key,
            MemCacheEntry { bytes: bytes.clone(), last_checked: Instant::now() },
        )
        .await;
    Ok((bytes, release_date))
}

/// Serve an episode image with episode-specific settings (position, direction, blur).
/// Uses the poster pipeline for ID resolution and ratings, but renders with episode
/// settings and landscape-aware target width.
pub async fn handle_episode_inner(
    state: &AppState,
    id_type_str: &str,
    id_value_jpg: &str,
    mut settings: RenderSettings,
    image_size: Option<ImageSize>,
) -> Result<(Bytes, Option<String>), AppError> {
    let id_type = id::IdType::parse(id_type_str)?;
    let id_value = id_value_jpg.strip_suffix(".jpg").unwrap_or(id_value_jpg);
    cache::validate_id_value(id_value)?;

    // Resolve episode-specific defaults
    settings.episode_badge_direction = settings.episode_badge_direction.resolve(settings.episode_position);
    settings.episode_badge_style = settings.episode_badge_style.resolve(settings.episode_badge_direction);

    let id_key = format!("{id_type_str}/{id_value}");

    // Fast path: try to reconstruct the cache key from SQLite-stored available
    // sources, avoiding external API calls entirely on cache hits.
    // When ratings are disabled the suffix is always "@", skip the SQLite lookup.
    let fast_path_available = if settings.episode_ratings_limit == 0 {
        Some(String::new())
    } else {
        read_available_ratings_cached(state, &id_key).await
    };
    if let Some(available) = fast_path_available {
        let ratings_suffix = ratings::badges_suffix_from_available(&available, &settings.ratings_order, &settings.ratings_exclude, settings.episode_ratings_limit);
        let suffix = settings_cache_suffix_with_ratings(&settings, cache::ImageType::Episode, image_size, &ratings_suffix);
        let cache_value = format!("{id_value}{suffix}");
        let cache_path = cache::typed_cache_path(&state.config.cache_dir, cache::ImageType::Episode, id_type_str, &cache_value)?;
        let cache_key = format!("{id_type_str}/{cache_value}");

        let cache_suffix: Arc<str> = suffix.into();
        if let Some(bytes) = check_caches(state, &cache_key, &cache_path, |s, k, p| {
            trigger_episode_refresh(s, k, p, id_type, id_value, &cache_suffix, &settings, image_size);
        }).await? {
            let release_date = cache::read_meta_db(&state.db, &cache_key).await;
            return Ok((bytes, release_date));
        }
    }

    // Slow path: resolve ID and fetch ratings (no episode uplift — this IS the episode endpoint)
    let skip_ratings = settings.episode_ratings_limit == 0;
    let (resolved, ratings_result, cross_ids) =
        resolve_with_ratings(state, id_type, id_value, ResolvePreference::Episode, skip_ratings).await?;

    // The episode endpoint only serves episodes — reject movies and series.
    if resolved.media_type != MediaType::Episode {
        return Err(AppError::BadRequest(format!(
            "{id_value} is a {}, not an episode — use the /{}-default/ endpoint instead",
            match resolved.media_type {
                MediaType::Movie => "movie",
                MediaType::Tv => "series",
                MediaType::Season => "season",
                MediaType::Episode => unreachable!(),
            },
            match resolved.media_type {
                MediaType::Movie => "poster",
                MediaType::Tv => "poster",
                MediaType::Season => "season",
                MediaType::Episode => unreachable!(),
            },
        )));
    }

    // Persist available sources for fast-path lookups.
    if !skip_ratings {
        let sources = ratings::available_sources_string(&ratings_result.badges);
        upsert_available_ratings_cached(state, &id_key, &sources, cross_ids.release_date.as_deref()).await;
    }

    let badges = ratings::apply_rating_preferences(ratings_result.badges, &settings.ratings_order, &settings.ratings_exclude, settings.episode_ratings_limit);
    let ratings_suffix = ratings::badges_cache_suffix(&badges);
    let suffix = settings_cache_suffix_with_ratings(&settings, cache::ImageType::Episode, image_size, &ratings_suffix);
    let cache_value = format!("{id_value}{suffix}");
    let cache_path = cache::typed_cache_path(&state.config.cache_dir, cache::ImageType::Episode, id_type_str, &cache_value)?;
    let cache_key = format!("{id_type_str}/{cache_value}");

    // Check caches (memory → filesystem) — may hit now if fast-path suffix
    // differed from actual badges (e.g. a rating source appeared/disappeared).
    let cache_suffix: Arc<str> = suffix.into();
    let release_date = cross_ids.release_date.clone();
    if let Some(bytes) = check_caches(state, &cache_key, &cache_path, |s, k, p| {
        trigger_episode_refresh(s, k, p, id_type, id_value, &cache_suffix, &settings, image_size);
    }).await? {
        return Ok((bytes, release_date));
    }

    // Request coalescing — concurrent requests for the same episode share one generation
    let rd = release_date.clone();
    let state2 = state.clone();
    let cache_path2 = cache_path.clone();
    let cache_key2 = cache_key.clone();
    let settings2 = settings.clone();
    let bytes: Bytes = state
        .image_inflight
        .try_get_with(cache_key.clone(), async move {
            let rendered = generate_episode(&state2, &resolved, badges, &settings2, image_size).await?;
            let bytes = post_render_cache(&state2, rendered, &cache_path2, &cache_key2, rd.as_deref(), cache::ImageType::Episode, cross_ids, id_type, cache_suffix.to_string()).await;
            Ok::<_, AppError>(bytes)
        })
        .await
        .map_err(AppError::from_cached)?;
    state
        .image_mem_cache
        .insert(cache_key, MemCacheEntry { bytes: bytes.clone(), last_checked: Instant::now() })
        .await;
    Ok((bytes, release_date))
}

/// Serve a logo or backdrop image. Tries TMDB primary with fanart fallback (default),
/// or fanart primary with TMDB fallback when image_source is Fanart.
/// Handles caching and negative-cache lookups.
pub async fn handle_logo_backdrop_inner(
    state: &AppState,
    id_type_str: &str,
    id_value_raw: &str,
    settings: &RenderSettings,
    lb_kind: LogoBackdropKind,
    image_size: Option<ImageSize>,
) -> Result<(Bytes, Option<String>), AppError> {
    let request_start = Instant::now();
    let fanart = state.fanart.as_ref();

    let kind: cache::ImageType = lb_kind.into();
    let id_type = IdType::parse(id_type_str)?;
    let id_value = kind.strip_ext(id_value_raw);
    cache::validate_id_value(id_value)?;
    let kind_prefix = kind.kind_prefix();
    let label = kind.label();

    // Use per-type rating limit for logos/backdrops
    let type_ratings_limit = match lb_kind {
        LogoBackdropKind::Logo => settings.logo_ratings_limit,
        LogoBackdropKind::Backdrop => settings.backdrop_ratings_limit,
    };
    let params = LbRenderParams::from_settings(lb_kind, settings);
    let type_badge_style = params.badge_style;
    let type_label_style = params.label_style;

    // Backdrops are language-agnostic (no text) — skip lang/textless entirely.
    // Logos ARE the text — textless makes no sense, only lang matters.
    let fanart_lang = match kind {
        cache::ImageType::Backdrop => "",
        _ => &settings.lang,
    };
    // Logos/backdrops never use textless — logos ARE text, backdrops have none.
    let fanart_textless = false;

    let neg_textless_key = format!("{id_type_str}/{id_value}{kind_prefix}_f_tl_neg");
    let textless_known_missing = fanart_textless
        && state.fanart_negative.get(&neg_textless_key).await.is_some();

    let neg_lang_key = format!("{id_type_str}/{id_value}{kind_prefix}_f_{}_neg", fanart_lang);
    let lang_known_missing = state.fanart_negative.get(&neg_lang_key).await.is_some();

    let failure_key = fanart_failure_key(id_type_str, id_value, kind_prefix);
    let recently_failed = state.fanart_failed.get(&failure_key).await.is_some();

    // When all fanart variants are known-missing, or fanart failed for this
    // title moments ago, skip the fanart call in the generation path. We still
    // try TMDB as a fallback rather than returning 404 immediately.
    let skip_fanart = recently_failed || (lang_known_missing && (!fanart_textless || textless_known_missing));

    let source_prefix = if settings.image_source.is_fanart() { "_f" } else { "_t" };
    let variant = match kind {
        cache::ImageType::Backdrop => format!("{kind_prefix}{source_prefix}"),
        cache::ImageType::Logo => format!("{kind_prefix}{source_prefix}_{fanart_lang}"),
        cache::ImageType::Poster | cache::ImageType::Episode | cache::ImageType::Season => return Err(AppError::Other("handle_logo_backdrop_inner only handles logos and backdrops".into())),
    };
    let image_type: cache::ImageType = lb_kind.into();

    let id_key = format!("{id_type_str}/{id_value}");

    // Fast path: try to reconstruct the cache key from SQLite-stored available
    // sources, avoiding external API calls on cache hits.
    // When ratings are disabled the suffix is always "@", skip the SQLite lookup.
    let fast_path_available = if type_ratings_limit == 0 {
        Some(String::new())
    } else {
        read_available_ratings_cached(state, &id_key).await
    };
    if let Some(available) = fast_path_available {
        let ratings_suffix = ratings::badges_suffix_from_available(&available, &settings.ratings_order, &settings.ratings_exclude, type_ratings_limit);
        let suffix = settings_cache_suffix_with_ratings(settings, kind, image_size, &ratings_suffix);
        let cache_key = format!("{id_type_str}/{id_value}{variant}{suffix}");
        let cache_path_base = format!("{id_value}{variant}{suffix}");
        let cache_path = cache::typed_cache_path(&state.config.cache_dir, image_type, id_type_str, &cache_path_base)?;

        let lb_cache_suffix: Arc<str> = format!("{variant}{suffix}").into();
        {
            let id_value = id_value.to_string();
            let lb_cache_suffix = lb_cache_suffix.clone();
            let settings = settings.clone();
            if let Some(bytes) = check_caches(state, &cache_key, &cache_path, |s, k, p| {
                trigger_logo_backdrop_refresh(s, k, p, id_type, &id_value, &lb_cache_suffix, &settings, lb_kind, image_size);
            }).await? {
                let release_date = cache::read_meta_db(&state.db, &cache_key).await;
                return Ok((bytes, release_date));
            }
        }
    }

    // Slow path: resolve ID and fetch ratings. Episodes are uplifted to
    // their parent series — logos/backdrops don't apply to episodes.
    let skip_ratings = type_ratings_limit == 0;
    let resolve_start = Instant::now();
    let (resolved, ratings_result, cross_ids) =
        resolve_with_ratings(state, id_type, id_value, ResolvePreference::Series, skip_ratings).await?;
    let resolve_ms = resolve_start.elapsed().as_millis() as u64;

    // Persist available sources for future fast-path lookups (always write,
    // even with external_cache_only — this is an optimization index, not a
    // disk cache, and the fast path depends on it).
    // Skip when ratings are disabled: no real source data to store.
    if !skip_ratings {
        let sources = ratings::available_sources_string(&ratings_result.badges);
        upsert_available_ratings_cached(state, &id_key, &sources, cross_ids.release_date.as_deref()).await;
    }

    let badges = ratings::apply_rating_preferences(ratings_result.badges, &settings.ratings_order, &settings.ratings_exclude, type_ratings_limit);
    let ratings_suffix = ratings::badges_cache_suffix(&badges);

    let suffix = settings_cache_suffix_with_ratings(settings, kind, image_size, &ratings_suffix);
    let cache_key = format!("{id_type_str}/{id_value}{variant}{suffix}");
    let cache_path_base = format!("{id_value}{variant}{suffix}");
    let cache_path = cache::typed_cache_path(&state.config.cache_dir, image_type, id_type_str, &cache_path_base)?;

    // Check caches (memory → filesystem) — may hit if SQLite was stale but
    // the correct cache entry already exists under the updated key.
    let lb_cache_suffix: Arc<str> = format!("{variant}{suffix}").into();
    {
        let id_value = id_value.to_string();
        let lb_cache_suffix = lb_cache_suffix.clone();
        let settings = settings.clone();
        if let Some(bytes) = check_caches(state, &cache_key, &cache_path, |s, k, p| {
            trigger_logo_backdrop_refresh(s, k, p, id_type, &id_value, &lb_cache_suffix, &settings, lb_kind, image_size);
        }).await? {
            return Ok((bytes, cross_ids.release_date));
        }
    }

    // Request coalescing — concurrent requests for the same logo/backdrop share one generation
    let generate_start = Instant::now();
    struct LbGenCtx {
        state: AppState,
        cache_key: String,
        cache_path: std::path::PathBuf,
        lb_cache_suffix: Arc<str>,
        fanart: Option<FanartClient>,
        image_source_is_fanart: bool,
        skip_fanart: bool,
        neg_textless_key: String,
        neg_lang_key: String,
        failure_key: String,
        type_badge_style: BadgeStyle,
        type_label_style: LabelStyle,
        type_appearance: BadgeAppearance,
        type_position: BadgePosition,
        type_badge_direction: BadgeDirection,
        type_badge_size: BadgeSize,
        type_edge_inset_x: i32,
        type_edge_inset_y: i32,
        badge_size_factor: f32,
        label: &'static str,
        resolved: id::ResolvedId,
        badges: Vec<ratings::RatingBadge>,
        cross_ids: CrossIdInfo,
    }
    let ctx = LbGenCtx {
        state: state.clone(),
        cache_key: cache_key.clone(),
        cache_path: cache_path.clone(),
        lb_cache_suffix: lb_cache_suffix.clone(),
        fanart: fanart.cloned(),
        image_source_is_fanart: settings.image_source.is_fanart(),
        skip_fanart,
        neg_textless_key,
        neg_lang_key,
        failure_key,
        type_badge_style,
        type_label_style,
        type_appearance: params.appearance,
        type_position: params.position,
        type_badge_direction: params.badge_direction,
        type_badge_size: params.badge_size,
        type_edge_inset_x: params.edge_inset_x,
        type_edge_inset_y: params.edge_inset_y,
        badge_size_factor: params.badge_size.scale_factor(),
        label,
        resolved: resolved.clone(),
        badges,
        cross_ids: cross_ids.clone(),
    };
    let bytes: Bytes = state
        .image_inflight
        .try_get_with(cache_key.clone(), async move {
            let ctx = ctx;

            // Determine source priority.
            // When skip_fanart is set (all fanart variants negative-cached),
            // avoid the fanart API call but still try TMDB.
            let fanart_is_primary = ctx.image_source_is_fanart && ctx.fanart.is_some();
            let try_fanart = !ctx.skip_fanart;
            let not_found = || AppError::IdNotFound(format!("no {} available", ctx.label));

            // Primary source, then fallback
            let (primary, fallback) = if fanart_is_primary {
                // Fanart preferred — try fanart first (unless skipped), then TMDB fallback
                let primary = if try_fanart {
                    if let Some(ref fc) = ctx.fanart {
                        try_fanart_with_negative_cache(
                            fc, &ctx.state, &ctx.resolved,
                            fanart_lang, fanart_textless, kind,
                            &ctx.neg_textless_key, &ctx.neg_lang_key, &ctx.failure_key,
                        ).await
                    } else {
                        None
                    }
                } else {
                    None
                };
                let fallback = if primary.is_none() {
                    try_tmdb_logo_backdrop(&ctx.state, &ctx.resolved, kind, fanart_lang, fanart_textless, image_size).await
                } else {
                    None
                };
                (primary, fallback)
            } else {
                // TMDB preferred — try TMDB first, then fanart fallback (unless skipped)
                let primary = try_tmdb_logo_backdrop(&ctx.state, &ctx.resolved, kind, fanart_lang, fanart_textless, image_size).await;
                let fallback = if primary.is_none() && try_fanart {
                    if let Some(ref fc) = ctx.fanart {
                        try_fanart_with_negative_cache(
                            fc, &ctx.state, &ctx.resolved,
                            fanart_lang, fanart_textless, kind,
                            &ctx.neg_textless_key, &ctx.neg_lang_key, &ctx.failure_key,
                        ).await
                    } else {
                        None
                    }
                } else {
                    None
                };
                (primary, fallback)
            };
            let image_bytes = match primary.or(fallback) {
                Some(b) => b,
                // Logos: try TMDB(default=en) as final fallback when the
                // requested language wasn't English (avoids a redundant call)
                None if kind == cache::ImageType::Logo && fanart_lang != "en" => {
                    try_tmdb_logo_backdrop(&ctx.state, &ctx.resolved, kind, "en", false, image_size)
                        .await
                        .ok_or_else(not_found)?
                }
                None => return Err(not_found()),
            };

            let resolved_size = resolve_image_size(image_size);
            let (target_width, badge_scale) = match lb_kind {
                LogoBackdropKind::Logo => (
                    resolved_size.logo_target_width(),
                    resolved_size.badge_scale(cache::ImageType::Logo) * ctx.badge_size_factor,
                ),
                LogoBackdropKind::Backdrop => (
                    resolved_size.backdrop_target_width(),
                    resolved_size.badge_scale(cache::ImageType::Backdrop) * ctx.badge_size_factor,
                ),
            };
            let bytes = match lb_kind {
                LogoBackdropKind::Logo => generate::generate_logo(image_bytes, ctx.badges, ctx.state.font.clone(), ctx.type_badge_style, ctx.type_label_style, ctx.type_appearance, ctx.state.render_semaphore.clone(), target_width, badge_scale).await?,
                LogoBackdropKind::Backdrop => generate::generate_backdrop(image_bytes, ctx.badges, ctx.state.font.clone(), ctx.state.config.image_quality, ctx.type_position, ctx.type_badge_style, ctx.type_label_style, ctx.type_appearance, ctx.type_badge_direction, ctx.state.render_semaphore.clone(), target_width, badge_scale, ctx.type_badge_size, ctx.type_edge_inset_x, ctx.type_edge_inset_y).await?,
            };

            let release_date = ctx.cross_ids.release_date.clone();
            let bytes = post_render_cache(&ctx.state, bytes, &ctx.cache_path, &ctx.cache_key, release_date.as_deref(), image_type, ctx.cross_ids, id_type, ctx.lb_cache_suffix.to_string()).await;
            Ok::<_, AppError>(bytes)
        })
        .await
        .map_err(AppError::from_cached)?;

    let total_ms = request_start.elapsed().as_millis() as u64;
    if total_ms > SLOW_REQUEST_MS {
        tracing::warn!(
            id = %id_key,
            kind = label,
            total_ms,
            resolve_ms,
            generate_ms = generate_start.elapsed().as_millis() as u64,
            "slow logo/backdrop request (generated)"
        );
    }

    state
        .image_mem_cache
        .insert(cache_key, MemCacheEntry { bytes: bytes.clone(), last_checked: Instant::now() })
        .await;
    Ok((bytes, cross_ids.release_date))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::db::{BadgeDirection, BadgePosition, BadgeSize, BadgeStyle, ImageSource, LabelStyle, RenderSettings};

    #[test]
    fn image_kind_prefix() {
        assert_eq!(cache::ImageType::Poster.kind_prefix(), "");
        assert_eq!(cache::ImageType::Logo.kind_prefix(), "_l");
        assert_eq!(cache::ImageType::Backdrop.kind_prefix(), "_b");
    }

    #[test]
    fn image_kind_file_ext() {
        assert_eq!(cache::ImageType::Poster.ext(), "jpg");
        assert_eq!(cache::ImageType::Logo.ext(), "png");
        assert_eq!(cache::ImageType::Backdrop.ext(), "jpg");
    }

    #[test]
    fn image_kind_strip_ext() {
        assert_eq!(cache::ImageType::Poster.strip_ext("tt123.jpg"), "tt123");
        assert_eq!(cache::ImageType::Poster.strip_ext("tt123"), "tt123");
        assert_eq!(cache::ImageType::Logo.strip_ext("tt123.png"), "tt123");
        assert_eq!(cache::ImageType::Logo.strip_ext("tt123"), "tt123");
        assert_eq!(cache::ImageType::Backdrop.strip_ext("tt123.jpg"), "tt123");
        assert_eq!(cache::ImageType::Backdrop.strip_ext("tt123"), "tt123");
        // Wrong extension is not stripped
        assert_eq!(cache::ImageType::Logo.strip_ext("tt123.jpg"), "tt123.jpg");
        assert_eq!(cache::ImageType::Poster.strip_ext("tt123.png"), "tt123.png");
    }

    #[test]
    fn image_kind_label() {
        assert_eq!(cache::ImageType::Poster.label(), "poster");
        assert_eq!(cache::ImageType::Logo.label(), "logo");
        assert_eq!(cache::ImageType::Backdrop.label(), "backdrop");
    }

    #[test]
    fn position_cache_suffix_all_positions() {
        assert_eq!(position_cache_suffix("bc"), ".pbc");
        assert_eq!(position_cache_suffix("tc"), ".ptc");
        assert_eq!(position_cache_suffix("l"), ".pl");
        assert_eq!(position_cache_suffix("r"), ".pr");
        assert_eq!(position_cache_suffix("tl"), ".ptl");
        assert_eq!(position_cache_suffix("tr"), ".ptr");
        assert_eq!(position_cache_suffix("bl"), ".pbl");
        assert_eq!(position_cache_suffix("br"), ".pbr");
    }

    #[test]
    fn badge_style_cache_suffix_values() {
        assert_eq!(badge_style_cache_suffix("h"), ".sh");
        assert_eq!(badge_style_cache_suffix("v"), ".sv");
    }

    #[test]
    fn label_style_cache_suffix_values() {
        assert_eq!(label_style_cache_suffix("t"), ".lt");
        assert_eq!(label_style_cache_suffix("i"), ".li");
    }

    #[test]
    fn badge_direction_cache_suffix_values() {
        assert_eq!(badge_direction_cache_suffix("h"), ".dh");
        assert_eq!(badge_direction_cache_suffix("v"), ".dv");
        assert_eq!(badge_direction_cache_suffix("d"), ".dd");
    }

    #[test]
    fn cross_id_info_merges_resolved_and_ratings() {
        let resolved = id::ResolvedId {
            imdb_id: Some("tt1234567".into()),
            tmdb_id: 100,
            tvdb_id: None,
            media_type: MediaType::Movie,
            poster_path: None,
            release_date: Some("2020-01-01".into()),
            episode: None,
            season: None,
        };
        let ratings = ratings::RatingsResult {
            badges: vec![],
            tmdb_id: Some(100),
            tvdb_id: Some(999),
            imdb_id: Some("tt1234567".into()),
        };
        let info = CrossIdInfo::from_resolved(&resolved, &ratings);
        assert_eq!(info.imdb_id.as_deref(), Some("tt1234567"));
        assert_eq!(info.tmdb_id, 100);
        // tvdb_id backfilled from ratings when resolved has None
        assert_eq!(info.tvdb_id, Some(999));
        assert_eq!(info.release_date.as_deref(), Some("2020-01-01"));
    }

    #[test]
    fn cross_id_info_resolved_takes_precedence() {
        let resolved = id::ResolvedId {
            imdb_id: Some("tt1111111".into()),
            tmdb_id: 200,
            tvdb_id: Some(500),
            media_type: MediaType::Tv,
            poster_path: None,
            release_date: None,
            episode: None,
            season: None,
        };
        let ratings = ratings::RatingsResult {
            badges: vec![],
            tmdb_id: Some(200),
            tvdb_id: Some(999),
            imdb_id: Some("tt2222222".into()),
        };
        let info = CrossIdInfo::from_resolved(&resolved, &ratings);
        // Resolved values take precedence over ratings
        assert_eq!(info.imdb_id.as_deref(), Some("tt1111111"));
        assert_eq!(info.tvdb_id, Some(500));
    }

    #[test]
    fn settings_hash_deterministic() {
        let s = RenderSettings::default();
        let h1 = settings_hash(&s, cache::ImageType::Poster, None);
        let h2 = settings_hash(&s, cache::ImageType::Poster, None);
        assert_eq!(h1, h2);
        assert_eq!(h1.len(), 32); // 16 bytes = 32 hex chars
    }

    #[test]
    fn settings_hash_differs_by_kind() {
        let s = RenderSettings::default();
        let poster = settings_hash(&s, cache::ImageType::Poster, None);
        let logo = settings_hash(&s, cache::ImageType::Logo, None);
        let backdrop = settings_hash(&s, cache::ImageType::Backdrop, None);
        assert_ne!(poster, logo);
        assert_ne!(poster, backdrop);
        assert_ne!(logo, backdrop);
    }

    #[test]
    fn settings_hash_differs_by_settings() {
        let s1 = RenderSettings::default();
        let mut s2 = RenderSettings::default();
        s2.ratings_limit = 5;
        assert_ne!(
            settings_hash(&s1, cache::ImageType::Poster, None),
            settings_hash(&s2, cache::ImageType::Poster, None)
        );
    }

    #[test]
    fn poster_fit_cache_suffix_tokens() {
        use crate::services::db::PosterFit;
        let mut s = RenderSettings::default();
        s.poster_fit = PosterFit::Native;
        let native = settings_cache_suffix(&s, cache::ImageType::Poster, None);
        s.poster_fit = PosterFit::Cover;
        let cover = settings_cache_suffix(&s, cache::ImageType::Poster, None);
        s.poster_fit = PosterFit::Pad;
        let pad = settings_cache_suffix(&s, cache::ImageType::Poster, None);
        // Native emits no token so pre-feature (native) poster cache keys stay valid.
        assert!(!native.contains(".f"), "native must not emit a fit token: {native}");
        assert!(cover.contains(".fc"), "cover token missing: {cover}");
        assert!(pad.contains(".fp"), "pad token missing: {pad}");
        assert_ne!(native, cover);
        assert_ne!(cover, pad);
    }

    #[test]
    fn settings_hash_differs_by_poster_fit() {
        use crate::services::db::PosterFit;
        let mut a = RenderSettings::default();
        a.poster_fit = PosterFit::Cover;
        let mut b = RenderSettings::default();
        b.poster_fit = PosterFit::Blur;
        assert_ne!(
            settings_hash(&a, cache::ImageType::Poster, None),
            settings_hash(&b, cache::ImageType::Poster, None)
        );
    }

    #[test]
    fn settings_cache_suffix_font_size_default_is_unchanged() {
        use crate::services::db::FontSize;
        // The default font size must not add a token, so cache keys written
        // before the setting existed stay valid (no migration). Pin the exact
        // default keys for every image type.
        let s = RenderSettings::default();
        assert_eq!(
            settings_cache_suffix_with_ratings(&s, cache::ImageType::Poster, None, "@ir"),
            "@ir.pbc.sd.lo.dd.bm.shr.bgd.zm"
        );
        assert_eq!(
            settings_cache_suffix_with_ratings(&s, cache::ImageType::Logo, None, "@ir"),
            "@ir.sv.lo.bm.shr.bgd.zm"
        );
        assert_eq!(
            settings_cache_suffix_with_ratings(&s, cache::ImageType::Backdrop, None, "@ir"),
            "@ir.ptr.sv.lo.dd.bm.shr.bgd.zm"
        );
        assert_eq!(
            settings_cache_suffix_with_ratings(&s, cache::ImageType::Episode, None, "@ir"),
            "@ir.ptr.sv.lo.dv.bl.shr.bgd.zm"
        );
        assert_eq!(s.poster_font_size, FontSize::Medium);
    }

    #[test]
    fn settings_cache_suffix_font_size_token_per_kind() {
        use crate::services::db::FontSize;
        for (fs, token) in [
            (FontSize::ExtraSmall, ".txs"),
            (FontSize::Small, ".ts"),
            (FontSize::Large, ".tl"),
            (FontSize::ExtraLarge, ".txl"),
        ] {
            let mut s = RenderSettings::default();
            s.poster_font_size = fs;
            s.logo_font_size = fs;
            s.backdrop_font_size = fs;
            s.episode_font_size = fs;
            s.season_font_size = fs;
            for kind in [cache::ImageType::Poster, cache::ImageType::Logo, cache::ImageType::Backdrop, cache::ImageType::Episode, cache::ImageType::Season] {
                let suffix = settings_cache_suffix(&s, kind, None);
                assert!(suffix.contains(&format!(".bgd{token}")), "{kind:?}/{fs:?}: font token sits after background: {suffix}");
                assert_ne!(suffix, settings_cache_suffix(&RenderSettings::default(), kind, None));
            }
        }
        // Each type reads its own font size field.
        let mut s = RenderSettings::default();
        s.poster_font_size = FontSize::ExtraLarge;
        assert!(settings_cache_suffix(&s, cache::ImageType::Poster, None).contains(".txl"));
        assert!(!settings_cache_suffix(&s, cache::ImageType::Logo, None).contains(".t"));
        assert!(!settings_cache_suffix(&s, cache::ImageType::Backdrop, None).contains(".t"));
        assert!(!settings_cache_suffix(&s, cache::ImageType::Episode, None).contains(".t"));
        assert!(!settings_cache_suffix(&s, cache::ImageType::Season, None).contains(".t"));
    }

    #[test]
    fn settings_hash_differs_by_font_size() {
        use crate::services::db::FontSize;
        let a = RenderSettings::default();
        let mut b = RenderSettings::default();
        b.poster_font_size = FontSize::Large;
        assert_ne!(
            settings_hash(&a, cache::ImageType::Poster, None),
            settings_hash(&b, cache::ImageType::Poster, None)
        );
    }

    #[test]
    fn settings_hash_differs_by_ratings_exclude() {
        let s1 = RenderSettings::default();
        let mut s2 = RenderSettings::default();
        s2.ratings_exclude = std::sync::Arc::from("rt");
        assert_ne!(
            settings_hash(&s1, cache::ImageType::Poster, None),
            settings_hash(&s2, cache::ImageType::Poster, None)
        );
    }

    #[test]
    fn settings_hash_differs_by_ratings_exclude_beyond_limit() {
        // Regression: `trakt` is beyond the default limit (3) in the all-sources
        // present prediction, so `ratings_cache_suffix` collapses it — but the
        // CDN hash must still differ, or partial-availability titles collide.
        let mut s1 = RenderSettings::default();
        s1.ratings_limit = 3;
        let mut s2 = s1.clone();
        s2.ratings_exclude = std::sync::Arc::from("trakt");
        assert_ne!(
            settings_hash(&s1, cache::ImageType::Poster, None),
            settings_hash(&s2, cache::ImageType::Poster, None),
            "configs differing only in ratings_exclude must not share a CDN hash"
        );
    }

    #[test]
    fn settings_hash_same_for_reordered_ratings_exclude() {
        // Canonical token means semantically-equal excludes dedupe (no false miss).
        let mut s1 = RenderSettings::default();
        let mut s2 = RenderSettings::default();
        s1.ratings_exclude = std::sync::Arc::from("rt,tmdb");
        s2.ratings_exclude = std::sync::Arc::from("tmdb,rt");
        assert_eq!(
            settings_hash(&s1, cache::ImageType::Poster, None),
            settings_hash(&s2, cache::ImageType::Poster, None)
        );
    }

    #[test]
    fn settings_hash_same_for_equivalent_settings() {
        let mut s1 = RenderSettings::default();
        let mut s2 = RenderSettings::default();
        // Different is_default flag shouldn't affect hash (it's metadata)
        s1.is_default = true;
        s2.is_default = false;
        assert_eq!(
            settings_hash(&s1, cache::ImageType::Poster, None),
            settings_hash(&s2, cache::ImageType::Poster, None)
        );
    }

    #[test]
    fn season_variant_always_carries_kind_prefix() {
        // Default case still gets `_s`, so a season key can never equal a poster key.
        assert_eq!(season_variant("en", false), "_s");
        assert_eq!(season_variant("en", true), "_s_t_tl");
        assert_eq!(season_variant("de", false), "_s_t_de");
        assert_eq!(season_variant("de", true), "_s_t_de_tl");
        assert_ne!(season_variant("en", false), tmdb_poster_variant("en", false));
    }

    #[test]
    fn external_alternate_id_season_qualifies_show_ids() {
        let season = id::SeasonInfo { show_tmdb_id: 1396, season_number: 2, poster_path: None };
        assert_eq!(
            external_alternate_id(&MediaType::Season, Some(&season), "tt0903747").as_deref(),
            Some("season-tt0903747-S2")
        );
        assert_eq!(
            external_alternate_id(&MediaType::Season, Some(&season), "81189").as_deref(),
            Some("season-81189-S2")
        );
        // No season info → no external alternate (never the bare show id).
        assert_eq!(external_alternate_id(&MediaType::Season, None, "tt0903747"), None);
        // Other kinds pass the id through unchanged.
        assert_eq!(external_alternate_id(&MediaType::Tv, None, "tt0903747").as_deref(), Some("tt0903747"));
        assert_eq!(external_alternate_id(&MediaType::Movie, None, "tt0111161").as_deref(), Some("tt0111161"));
    }

    #[test]
    fn settings_hash_differs_by_season_settings() {
        use crate::services::db::{BadgePosition, BadgeSize};
        let s1 = RenderSettings::default();
        let mut s2 = RenderSettings::default();
        s2.season_position = BadgePosition::TopRight;
        assert_ne!(
            settings_hash(&s1, cache::ImageType::Season, None),
            settings_hash(&s2, cache::ImageType::Season, None)
        );
        let mut s3 = RenderSettings::default();
        s3.season_badge_size = BadgeSize::ExtraLarge;
        assert_ne!(
            settings_hash(&s1, cache::ImageType::Season, None),
            settings_hash(&s3, cache::ImageType::Season, None)
        );
        let mut s4 = RenderSettings::default();
        s4.season_ratings_limit = 1;
        assert_ne!(
            settings_hash(&s1, cache::ImageType::Season, None),
            settings_hash(&s4, cache::ImageType::Season, None)
        );
    }

    #[test]
    fn settings_cache_suffix_season_uses_season_settings_only() {
        use crate::services::db::{BadgeBackground, BadgePosition, BadgeShape, BadgeSize, LabelStyle};
        let base = RenderSettings::default();
        let base_suffix = settings_cache_suffix(&base, cache::ImageType::Season, None);

        // Each season_* field changes the season suffix.
        let mut s = RenderSettings::default();
        s.season_position = BadgePosition::TopLeft;
        assert!(settings_cache_suffix(&s, cache::ImageType::Season, None).contains(".ptl"));
        let mut s = RenderSettings::default();
        s.season_badge_style = BadgeStyle::Horizontal;
        assert!(settings_cache_suffix(&s, cache::ImageType::Season, None).contains(".sh"));
        let mut s = RenderSettings::default();
        s.season_label_style = LabelStyle::Icon;
        assert_ne!(settings_cache_suffix(&s, cache::ImageType::Season, None), base_suffix);
        let mut s = RenderSettings::default();
        s.season_badge_direction = crate::services::db::BadgeDirection::Horizontal;
        assert_ne!(settings_cache_suffix(&s, cache::ImageType::Season, None), base_suffix);
        let mut s = RenderSettings::default();
        s.season_badge_size = BadgeSize::Small;
        assert_ne!(settings_cache_suffix(&s, cache::ImageType::Season, None), base_suffix);
        let mut s = RenderSettings::default();
        s.season_badge_shape = BadgeShape::Pill;
        assert!(settings_cache_suffix(&s, cache::ImageType::Season, None).contains(".shp"));
        let mut s = RenderSettings::default();
        s.season_badge_background = BadgeBackground::Dark;
        assert_ne!(settings_cache_suffix(&s, cache::ImageType::Season, None), base_suffix);
        let mut s = RenderSettings::default();
        s.season_ratings_limit = 1;
        assert_ne!(settings_cache_suffix(&s, cache::ImageType::Season, None), base_suffix);

        // Poster/episode-only fields do not leak into the season suffix.
        let mut s = RenderSettings::default();
        s.poster_position = BadgePosition::TopLeft;
        s.poster_badge_style = BadgeStyle::Horizontal;
        s.poster_badge_size = BadgeSize::Small;
        s.poster_badge_split = true;
        s.episode_position = BadgePosition::TopRight;
        s.episode_blur = true;
        s.ratings_limit = 1;
        assert_eq!(settings_cache_suffix(&s, cache::ImageType::Season, None), base_suffix);
    }

    #[test]
    fn settings_hash_differs_by_episode_settings() {
        let s1 = RenderSettings::default();
        let mut s2 = RenderSettings::default();
        s2.episode_blur = true;
        assert_ne!(
            settings_hash(&s1, cache::ImageType::Episode, None),
            settings_hash(&s2, cache::ImageType::Episode, None)
        );

        let mut s3 = RenderSettings::default();
        s3.episode_position = crate::services::db::BadgePosition::BottomCenter;
        assert_ne!(
            settings_hash(&s1, cache::ImageType::Episode, None),
            settings_hash(&s3, cache::ImageType::Episode, None)
        );
    }

    #[test]
    fn image_size_cache_suffix_values() {
        use crate::services::db::ImageSize;
        assert_eq!(image_size_cache_suffix(None), ".zm");
        assert_eq!(image_size_cache_suffix(Some(ImageSize::Small)), ".zs");
        assert_eq!(image_size_cache_suffix(Some(ImageSize::Medium)), ".zm");
        assert_eq!(image_size_cache_suffix(Some(ImageSize::Large)), ".zl");
        assert_eq!(image_size_cache_suffix(Some(ImageSize::VeryLarge)), ".zvl");
    }

    #[test]
    fn cross_id_info_backfills_imdb_from_ratings() {
        let resolved = id::ResolvedId {
            imdb_id: None,
            tmdb_id: 300,
            tvdb_id: None,
            media_type: MediaType::Movie,
            poster_path: None,
            release_date: None,
            episode: None,
            season: None,
        };
        let ratings = ratings::RatingsResult {
            badges: vec![],
            tmdb_id: None,
            tvdb_id: Some(777),
            imdb_id: Some("tt9999999".into()),
        };
        let info = CrossIdInfo::from_resolved(&resolved, &ratings);
        // Both backfilled from ratings
        assert_eq!(info.imdb_id.as_deref(), Some("tt9999999"));
        assert_eq!(info.tvdb_id, Some(777));
    }

    #[test]
    fn settings_cache_suffix_poster_includes_all_parts() {
        let s = RenderSettings::default();
        let suffix = settings_cache_suffix(&s, cache::ImageType::Poster, None);
        // Should contain ratings, position, badge style, label style, direction, and size suffixes
        assert!(suffix.contains(".p"), "missing position suffix");
        assert!(suffix.contains(".s"), "missing badge style suffix");
        assert!(suffix.contains(".l"), "missing label style suffix");
        assert!(suffix.contains(".d"), "missing badge direction suffix");
        assert!(suffix.contains(".z"), "missing image size suffix");
    }

    #[test]
    fn settings_cache_suffix_logo_no_position_or_direction() {
        let s = RenderSettings::default();
        let suffix = settings_cache_suffix(&s, cache::ImageType::Logo, None);
        // Logos don't have position or direction
        assert!(!suffix.contains(".p"), "logo should not have position suffix");
        assert!(!suffix.contains(".d"), "logo should not have direction suffix");
        // But should have badge style, label style, and size
        assert!(suffix.contains(".s"), "missing badge style suffix");
        assert!(suffix.contains(".l"), "missing label style suffix");
        assert!(suffix.contains(".z"), "missing image size suffix");
    }

    #[test]
    fn settings_cache_suffix_backdrop_includes_position_and_direction() {
        let s = RenderSettings::default();
        let suffix = settings_cache_suffix(&s, cache::ImageType::Backdrop, None);
        assert!(suffix.contains(".p"), "backdrop should have position suffix");
        assert!(suffix.contains(".d"), "backdrop should have direction suffix");
        assert!(suffix.contains(".s"), "missing badge style suffix");
        assert!(suffix.contains(".l"), "missing label style suffix");
        assert!(suffix.contains(".z"), "missing image size suffix");
    }

    #[test]
    fn settings_cache_suffix_uses_per_kind_settings() {
        let mut s = RenderSettings::default();
        s.poster_badge_style = BadgeStyle::Horizontal;
        s.logo_badge_style = BadgeStyle::Vertical;
        s.backdrop_badge_style = BadgeStyle::Vertical;
        let poster = settings_cache_suffix(&s, cache::ImageType::Poster, None);
        let logo = settings_cache_suffix(&s, cache::ImageType::Logo, None);
        assert!(poster.contains(".sh"), "poster should use poster_badge_style");
        assert!(logo.contains(".sv"), "logo should use logo_badge_style");
    }

    #[test]
    fn settings_cache_suffix_pill_normalizes_style_token() {
        use crate::services::db::BadgeShape;
        // Pills always render horizontally, so pill+vertical and pill+horizontal
        // must collapse to the same cache key (no duplicate cache entries for
        // byte-identical output). The rounded variants stay distinct.
        let mut pill_v = RenderSettings::default();
        pill_v.poster_badge_style = BadgeStyle::Vertical;
        pill_v.poster_badge_shape = BadgeShape::Pill;
        let mut pill_h = RenderSettings::default();
        pill_h.poster_badge_style = BadgeStyle::Horizontal;
        pill_h.poster_badge_shape = BadgeShape::Pill;
        assert_eq!(
            settings_cache_suffix(&pill_v, cache::ImageType::Poster, None),
            settings_cache_suffix(&pill_h, cache::ImageType::Poster, None),
            "pill+vertical and pill+horizontal should share a cache key",
        );
        // The configured vertical style is normalized away (no `.sv` token), and
        // the pill shape suffix is present.
        let suffix = settings_cache_suffix(&pill_v, cache::ImageType::Poster, None);
        assert!(!suffix.contains(".sv"), "pill should not keep the vertical style token");
        assert!(suffix.contains(".shp"), "pill shape suffix present");

        // Rounded badges still honour the configured style.
        let mut round_v = RenderSettings::default();
        round_v.poster_badge_style = BadgeStyle::Vertical;
        let mut round_h = RenderSettings::default();
        round_h.poster_badge_style = BadgeStyle::Horizontal;
        assert_ne!(
            settings_cache_suffix(&round_v, cache::ImageType::Poster, None),
            settings_cache_suffix(&round_h, cache::ImageType::Poster, None),
            "rounded vertical and horizontal should stay distinct",
        );
    }

    #[test]
    fn settings_cache_suffix_uses_per_kind_ratings_limit() {
        let mut s = RenderSettings::default();
        s.ratings_limit = 3;
        s.logo_ratings_limit = 5;
        s.backdrop_ratings_limit = 2;
        let poster = settings_cache_suffix(&s, cache::ImageType::Poster, None);
        let logo = settings_cache_suffix(&s, cache::ImageType::Logo, None);
        let backdrop = settings_cache_suffix(&s, cache::ImageType::Backdrop, None);
        // Different ratings limits should produce different suffixes
        assert_ne!(poster, logo);
        assert_ne!(logo, backdrop);
    }

    #[test]
    fn settings_cache_suffix_varies_with_image_size() {
        let s = RenderSettings::default();
        let medium = settings_cache_suffix(&s, cache::ImageType::Poster, None);
        let large = settings_cache_suffix(&s, cache::ImageType::Poster, Some(ImageSize::Large));
        assert_ne!(medium, large);
        assert!(medium.ends_with(".zm"));
        assert!(large.ends_with(".zl"));
    }

    #[test]
    fn settings_cache_suffix_ignores_source_fields() {
        let mut s1 = RenderSettings::default();
        let mut s2 = RenderSettings::default();
        // These fields are handled by code path / variant, not suffix
        s1.image_source = ImageSource::Tmdb;
        s2.image_source = ImageSource::Fanart;
        s1.lang = "en".into();
        s2.lang = "de".into();
        s1.textless = false;
        s2.textless = true;
        assert_eq!(
            settings_cache_suffix(&s1, cache::ImageType::Poster, None),
            settings_cache_suffix(&s2, cache::ImageType::Poster, None)
        );
    }

    #[test]
    fn cache_suffix_differs_by_actual_badges() {
        // Two movies with the same settings but different available rating sources
        // should produce different cache keys when using settings_cache_suffix_with_ratings.
        let s = RenderSettings::default();

        let suffix_imdb_rt = settings_cache_suffix_with_ratings(&s, cache::ImageType::Poster, None, "@ir");
        let suffix_imdb_rt_lb = settings_cache_suffix_with_ratings(&s, cache::ImageType::Poster, None, "@irl");
        let suffix_none = settings_cache_suffix_with_ratings(&s, cache::ImageType::Poster, None, "@");

        assert_ne!(suffix_imdb_rt, suffix_imdb_rt_lb, "different badge sets must produce different suffixes");
        assert_ne!(suffix_imdb_rt, suffix_none, "badges vs no badges must differ");
        assert_ne!(suffix_imdb_rt_lb, suffix_none);

        // Same badges should produce the same suffix
        let suffix_imdb_rt_2 = settings_cache_suffix_with_ratings(&s, cache::ImageType::Poster, None, "@ir");
        assert_eq!(suffix_imdb_rt, suffix_imdb_rt_2);
    }

    // --- LbRenderParams tests ---

    #[test]
    fn lb_render_params_logo_uses_hardcoded_defaults() {
        let settings = RenderSettings {
            logo_badge_style: BadgeStyle::Horizontal,
            logo_label_style: LabelStyle::Icon,
            logo_badge_size: BadgeSize::Large,
            // Backdrop fields should be ignored for logo
            backdrop_position: BadgePosition::BottomLeft,
            backdrop_badge_direction: BadgeDirection::Horizontal,
            backdrop_badge_style: BadgeStyle::Vertical,
            ..RenderSettings::default()
        };
        let p = LbRenderParams::from_settings(LogoBackdropKind::Logo, &settings);
        assert_eq!(p.position, BadgePosition::TopRight);
        assert_eq!(p.badge_direction, BadgeDirection::Vertical);
        assert_eq!(p.badge_style, BadgeStyle::Horizontal);
        assert_eq!(p.label_style, LabelStyle::Icon);
        assert_eq!(p.badge_size, BadgeSize::Large);
    }

    #[test]
    fn lb_render_params_backdrop_reads_settings() {
        let settings = RenderSettings {
            backdrop_position: BadgePosition::BottomCenter,
            backdrop_badge_direction: BadgeDirection::Horizontal,
            backdrop_badge_style: BadgeStyle::Vertical,
            backdrop_label_style: LabelStyle::Official,
            backdrop_badge_size: BadgeSize::ExtraSmall,
            ..RenderSettings::default()
        };
        let p = LbRenderParams::from_settings(LogoBackdropKind::Backdrop, &settings);
        assert_eq!(p.position, BadgePosition::BottomCenter);
        assert_eq!(p.badge_direction, BadgeDirection::Horizontal);
        // badge_style Vertical stays Vertical (not Default), unaffected by direction
        assert_eq!(p.badge_style, BadgeStyle::Vertical);
        assert_eq!(p.label_style, LabelStyle::Official);
        assert_eq!(p.badge_size, BadgeSize::ExtraSmall);
    }

    #[test]
    fn lb_render_params_backdrop_resolves_default_direction() {
        // BottomCenter is center-horizontal → Default direction resolves to Horizontal
        let settings = RenderSettings {
            backdrop_position: BadgePosition::BottomCenter,
            backdrop_badge_direction: BadgeDirection::Default,
            backdrop_badge_style: BadgeStyle::Default,
            ..RenderSettings::default()
        };
        let p = LbRenderParams::from_settings(LogoBackdropKind::Backdrop, &settings);
        assert_eq!(p.badge_direction, BadgeDirection::Horizontal);
        // Default style resolves to match direction (Horizontal)
        assert_eq!(p.badge_style, BadgeStyle::Horizontal);
    }

    #[test]
    fn lb_render_params_backdrop_resolves_default_direction_vertical() {
        // TopRight is not center-horizontal → Default direction resolves to Vertical
        let settings = RenderSettings {
            backdrop_position: BadgePosition::TopRight,
            backdrop_badge_direction: BadgeDirection::Default,
            backdrop_badge_style: BadgeStyle::Default,
            ..RenderSettings::default()
        };
        let p = LbRenderParams::from_settings(LogoBackdropKind::Backdrop, &settings);
        assert_eq!(p.badge_direction, BadgeDirection::Vertical);
        assert_eq!(p.badge_style, BadgeStyle::Vertical);
    }

    #[test]
    fn lb_render_params_backdrop_reads_edge_insets() {
        let settings = RenderSettings {
            backdrop_position: BadgePosition::TopRight,
            backdrop_edge_inset_x: 8,
            backdrop_edge_inset_y: 3,
            ..RenderSettings::default()
        };
        let p = LbRenderParams::from_settings(LogoBackdropKind::Backdrop, &settings);
        assert_eq!(p.edge_inset_x, 8);
        assert_eq!(p.edge_inset_y, 3);
        // Logos never inset.
        let logo = LbRenderParams::from_settings(LogoBackdropKind::Logo, &settings);
        assert_eq!(logo.edge_inset_x, 0);
        assert_eq!(logo.edge_inset_y, 0);
    }

    #[test]
    fn edge_inset_suffix_only_tokenizes_active_axes() {
        // Corner: both axes apply.
        assert_eq!(edge_inset_cache_suffix(BadgePosition::TopRight, 8, 3), ".eh8.ev3");
        assert_eq!(edge_inset_cache_suffix(BadgePosition::BottomLeft, 5, 10), ".eh5.ev10");
        // Right edge is vertically centered → vertical inset is dropped.
        assert_eq!(edge_inset_cache_suffix(BadgePosition::Right, 8, 3), ".eh8");
        // Top center is horizontally centered → horizontal inset is dropped.
        assert_eq!(edge_inset_cache_suffix(BadgePosition::TopCenter, 8, 3), ".ev3");
        // Zero (or default) insets add no token, so existing keys are unchanged.
        assert_eq!(edge_inset_cache_suffix(BadgePosition::TopRight, 0, 0), "");
    }

    #[test]
    fn backdrop_cache_suffix_includes_edge_inset_only_when_set() {
        let base = RenderSettings { backdrop_position: BadgePosition::TopRight, ..RenderSettings::default() };
        let without = settings_cache_suffix(&base, cache::ImageType::Backdrop, None);
        let with = settings_cache_suffix(
            &RenderSettings { backdrop_edge_inset_x: 8, backdrop_edge_inset_y: 3, ..base.clone() },
            cache::ImageType::Backdrop,
            None,
        );
        // Default (0/0) must match the pre-feature key; a non-zero inset diverges.
        assert!(!without.contains(".eh") && !without.contains(".ev"));
        assert!(with.contains(".eh8.ev3"));
        assert_ne!(without, with);
    }

    #[test]
    fn tmdb_poster_variant_all_combinations() {
        // Default case: no variant (backward compatible)
        assert_eq!(tmdb_poster_variant("en", false), "");
        // English + textless
        assert_eq!(tmdb_poster_variant("en", true), "_t_tl");
        // Non-English, no textless
        assert_eq!(tmdb_poster_variant("de", false), "_t_de");
        // Non-English + textless
        assert_eq!(tmdb_poster_variant("de", true), "_t_de_tl");
        assert_eq!(tmdb_poster_variant("fr", false), "_t_fr");
        assert_eq!(tmdb_poster_variant("ja", true), "_t_ja_tl");
    }
}
