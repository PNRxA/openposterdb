use axum::http::header;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use moka::ops::compute::Op;
use sha2::{Sha256, Digest};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use crate::cache::{self, AvailableRatingsEntry, ImageData, MemCacheEntry, PersistedRatings, StoredRatings};
use crate::error::AppError;
use crate::id::{self, IdType, MediaType, ResolvePreference, format_tmdb_id_value};
use crate::image::cache_key::ParsedKey;
use crate::image::generate;
use crate::services::db::{BadgeAppearance, BadgeDirection, BadgePosition, BadgeSize, BadgeStyle, ImageSize, LabelStyle, RenderSettings};
use crate::services::fanart::{FanartClient, FanartImages, FanartPoster, PosterMatch};
use crate::services::lang::lang_base;
use crate::services::ratings;
use crate::services::usage::Outcome;
use crate::AppState;

/// Threshold (ms) above which requests are logged as slow.
const SLOW_REQUEST_MS: u64 = 2000;

/// An image on its way to the caller, with what is needed to record its CDN address.
#[derive(Clone, Debug)]
pub struct Served {
    pub bytes: Bytes,
    /// Strong `ETag` of the bytes.
    pub etag: header::HeaderValue,
    pub release_date: Option<String>,
    /// Key in `image_mem_cache` and `image_meta`. `None` when another request that
    /// was waiting for the same render reports it.
    pub cache_key: Option<String>,
    /// The flag of the entry in `image_mem_cache` (see [`MemCacheEntry`]).
    pub address_known: Arc<AtomicBool>,
    /// Whether the image was made for this request, alone or for others too, rather
    /// than found in a cache.
    pub rendered: bool,
}

impl Served {
    /// A cached image.
    fn new(entry: MemCacheEntry, cache_key: String) -> Self {
        Self {
            bytes: entry.bytes,
            etag: entry.etag,
            release_date: entry.release_date.map(|d| d.to_string()),
            cache_key: Some(cache_key),
            address_known: entry.address_known,
            rendered: false,
        }
    }
}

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
/// Uses `ratings_cache_suffix()` for the ratings portion, which only depends on the
/// settings and can differ from the badges. For cache keys that reflect *actual*
/// rendered badges, use `settings_cache_suffix_with_ratings()` with a pre-computed
/// ratings suffix. For CDN addresses, use `settings_hash()`.
pub fn settings_cache_suffix(
    settings: &RenderSettings,
    kind: cache::ImageType,
    image_size: Option<ImageSize>,
) -> String {
    let ratings_suffix = ratings::ratings_cache_suffix(&settings.ratings_order, &settings.ratings_exclude, ratings_limit(settings, kind));
    settings_cache_suffix_with_ratings(settings, kind, image_size, &ratings_suffix)
}

/// How many ratings an image of this kind shows at most.
fn ratings_limit(settings: &RenderSettings, kind: cache::ImageType) -> i32 {
    match kind {
        cache::ImageType::Poster => settings.ratings_limit,
        cache::ImageType::Logo => settings.logo_ratings_limit,
        cache::ImageType::Backdrop => settings.backdrop_ratings_limit,
        cache::ImageType::Episode => settings.episode_ratings_limit,
    }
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
        ratings_exclude: _,     // folded into the ratings suffix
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
        poster_font_size: _,
        logo_font_size: _,
        backdrop_font_size: _,
        episode_font_size: _,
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
    }
}

/// Compute a stable 32-hex-char settings hash for CDN content-addressed URLs.
/// Two users with identical effective settings for the same image type produce
/// the same hash, enabling Cloudflare cache deduplication.
///
/// Orders of ratings that give the same badges for every title share a hash, and others
/// don't. Changing `default_ratings_order` or `BADGE_ORDER` changes the hashes of many
/// settings, so the CDN has to fetch their images again. With another default order, some
/// hashes also come to mean other settings than before, while the CDN has the old images.
///
/// **Important:** Every field that affects rendered output must be included here.
/// When adding new settings, add them to the hash to prevent CDN cache collisions.
pub fn settings_hash(settings: &RenderSettings, kind: cache::ImageType, image_size: Option<ImageSize>) -> String {
    let mut hasher = Sha256::new();

    hasher.update(kind.label().as_bytes());
    hasher.update(b"\0");

    // Render-affecting settings (via exhaustive destructure in settings_cache_suffix_with_ratings)
    let (ratings_suffix, ratings_beyond_limit) =
        ratings::ratings_order_suffixes(&settings.ratings_order, &settings.ratings_exclude, ratings_limit(settings, kind));
    hasher.update(settings_cache_suffix_with_ratings(settings, kind, image_size, &ratings_suffix).as_bytes());
    hasher.update(b"\0");

    // `ratings_exclude` independently: excluding a source that sits beyond the limit
    // can leave the ratings parts as they are, but such configs still render
    // differently for titles with partial source availability. Hash a canonical
    // exclude token so two configs differing only in ratings_exclude never share a
    // CDN URL.
    hasher.update(ratings::exclude_cache_token(&settings.ratings_exclude).as_bytes());
    hasher.update(b"\0");

    // Source-selection settings (not in cache suffix because handled by code path/variant)
    hasher.update(settings.image_source.as_str().as_bytes());
    hasher.update(b"\0");
    hasher.update(settings.lang.as_bytes());
    hasher.update(b"\0");
    hasher.update(if settings.textless { b"1" } else { b"0" });

    // The order of the ratings beyond the limit matters for titles that lack earlier
    // ones. Nothing is added if they are in the default order, so the default settings
    // keep the address they had before this was part of it. So do others that leave the
    // rest in that order, e.g. with one source moved to the front. Most orders that
    // don't, or don't name all sources, got a new address.
    if !ratings_beyond_limit.is_empty() {
        hasher.update(b"\0");
        hasher.update(ratings_beyond_limit.as_bytes());
    }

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
/// - After that → `min_stale_secs` plus a quarter of the film's age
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
async fn read_available_ratings_cached(state: &AppState, id_key: &str) -> Option<StoredRatings> {
    let db = state.db.clone();
    let min_stale = state.config.ratings_min_stale_secs;
    let max_age = state.config.ratings_max_age_secs;
    let id_key_owned = id_key.to_owned();
    let entry = state
        .available_ratings_cache
        .try_get_with(id_key.to_string(), async move {
            let row = cache::read_available_ratings(&db, &id_key_owned, min_stale, max_age).await;
            Ok::<_, std::convert::Infallible>(AvailableRatingsEntry {
                is_expired: row.as_ref().is_some_and(|row| row.is_expired),
                sources: row.map(|row| row.sources),
                persisted: None,
            })
        })
        .await
        .ok()?;
    Some(StoredRatings { sources: entry.sources?, is_expired: entry.is_expired })
}

/// Upper bound on how long an unchanged `available_ratings` row goes without
/// being written again.
const AVAILABLE_RATINGS_REWRITE_SECS: u64 = 600;

/// Persist available sources to SQLite and update the in-memory cache.
///
/// Fanart-preferred posters reach this on every request, cached or not, so
/// nothing is written when this process stored the very same values moments ago.
/// The row's `updated_at` can then lag by up to the skip window. That is
/// harmless: it is only used to decide when the row is too old to trust, so the
/// row merely expires that much early and its sources are looked up again. The
/// window never exceeds the shortest staleness interval, and a purge drops the
/// in-memory entry, so the next request writes the row back.
async fn upsert_available_ratings_cached(
    state: &AppState,
    id_key: &str,
    sources: &str,
    release_date: Option<&str>,
) {
    let skip_window = std::time::Duration::from_secs(
        AVAILABLE_RATINGS_REWRITE_SECS.min(state.config.ratings_min_stale_secs),
    );
    if let Some(entry) = state.available_ratings_cache.get(id_key).await
        && entry.persisted_within(sources, release_date, skip_window)
    {
        return;
    }

    let persisted = match cache::upsert_available_ratings(&state.db, id_key, sources, release_date).await {
        Ok(()) => Some(PersistedRatings {
            release_date: release_date.map(str::to_string),
            at: Instant::now(),
        }),
        Err(e) => {
            tracing::warn!(error = %e, key = %id_key, "available_ratings upsert failed");
            None
        }
    };
    // Update the in-memory cache so subsequent requests don't hit SQLite
    state
        .available_ratings_cache
        .insert(
            id_key.to_string(),
            AvailableRatingsEntry { sources: Some(sources.to_string()), is_expired: false, persisted },
        )
        .await;
}

/// Store which rating sources a title has, or return the stored ones if they are
/// better (see [`keep_better_ratings`]).
async fn store_available_ratings(
    state: &AppState,
    id_key: &str,
    result: &ratings::RatingsResult,
    release_date: Option<&str>,
) -> Result<Option<String>, AppError> {
    if let Some(stored) = keep_better_ratings(state, id_key, result).await? {
        return Ok(Some(stored));
    }
    let sources = ratings::available_sources_string(&result.badges);
    upsert_available_ratings_cached(state, id_key, &sources, release_date).await;
    Ok(None)
}

/// If a provider failed and the title is known to have ratings that are missing
/// now, the stored row is left as it is and its sources are returned: the images
/// made with them are better than anything that could be rendered now. They are
/// put in memory even if the row has expired, so that the next requests find
/// those images without looking up the title.
///
/// If a provider failed and the row can't be read, nothing is known about what is
/// missing. Nothing must be stored then, and the result is an error.
async fn keep_better_ratings(
    state: &AppState,
    id_key: &str,
    result: &ratings::RatingsResult,
) -> Result<Option<String>, AppError> {
    if !result.incomplete {
        return Ok(None);
    }
    let sources = ratings::available_sources_string(&result.badges);
    let stored = cache::read_stored_ratings(&state.db, id_key).await.map_err(|e| {
        tracing::warn!(error = %e, key = %id_key, "available_ratings read failed");
        AppError::RatingsIncomplete
    })?;
    let better = stored.filter(|stored| stored.chars().any(|c| !sources.contains(c)));
    if let Some(ref stored) = better {
        keep_stored_ratings(state, id_key, stored).await;
    }
    Ok(better)
}

/// Put a row's sources in memory although the row may have expired. Until the entry
/// leaves memory, they are used like those of a current row.
async fn keep_stored_ratings(state: &AppState, id_key: &str, stored: &str) {
    let entry = AvailableRatingsEntry { sources: Some(stored.to_string()), is_expired: false, persisted: None };
    state.available_ratings_cache.insert(id_key.to_string(), entry).await;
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

    // When an episode ID hits a non-episode endpoint, re-resolve to the
    // parent series so ratings and assets are series-level.
    if preference == ResolvePreference::Series && resolved.media_type == MediaType::Episode {
        if let Some(ref ep) = resolved.episode {
            let series_id = id::format_tmdb_id_value(ep.show_tmdb_id, &MediaType::Tv, None);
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
}

impl CrossIdInfo {
    /// Build from a resolved ID, merging in any extra IDs from the ratings response.
    ///
    /// A movie's TVDB id is not taken from the ratings. TVDB numbers movies and
    /// series separately, so the copy could be served for an unrelated series,
    /// and TMDB usually can't look a movie up by its TVDB id.
    fn from_resolved(resolved: &id::ResolvedId, ratings: &ratings::RatingsResult) -> Self {
        let ratings_tvdb_id = match resolved.media_type {
            MediaType::Movie => None,
            MediaType::Tv | MediaType::Episode => ratings.tvdb_id,
        };
        Self {
            imdb_id: resolved.imdb_id.clone().or_else(|| ratings.imdb_id.clone()),
            tmdb_id: resolved.tmdb_id,
            tvdb_id: resolved.tvdb_id.or(ratings_tvdb_id),
            media_type: resolved.media_type,
            release_date: resolved.release_date.clone(),
            episode: resolved.episode.clone(),
        }
    }
}

/// Spawn a background task to write cache entries for all alternate IDs.
/// Uses `CrossIdInfo` to determine alternate ID paths.
/// `cache_suffix` is everything after the ID in the image's own cache key,
/// including any variant (e.g. `_t_de`), not just the settings suffix.
/// All writes are best-effort — errors are logged but not propagated.
/// Does NOT populate memory cache; alternate keys get promoted on first actual request.
/// Does nothing with `external_cache_only`: there are no files to share, and
/// rows alone would only add images nobody requested to the admin pages.
fn spawn_cross_id_cache(
    state: &AppState,
    cross_ids: CrossIdInfo,
    id_type: IdType,
    cache_suffix: String,
    image_type: cache::ImageType,
    bytes: Bytes,
) {
    if state.config.external_cache_only {
        return;
    }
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

        if let Some(ref imdb_id) = cross_ids.imdb_id {
            if id_type != IdType::Imdb {
                alternates.push(("imdb", imdb_id.clone()));
            }
        }
        {
            let tmdb_val = format_tmdb_id_value(cross_ids.tmdb_id, &cross_ids.media_type, cross_ids.episode.as_ref());
            if id_type != IdType::Tmdb {
                alternates.push(("tmdb", tmdb_val));
            }
        }
        if let Some(tvdb_id) = cross_ids.tvdb_id {
            if id_type != IdType::Tvdb {
                alternates.push(("tvdb", tvdb_id.to_string()));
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
            set.spawn(async move {
                if let Err(e) = state.title_sweeps.write(&alt_cache_path, bytes).await {
                    tracing::warn!(error = %e, key = %alt_cache_key, "cross-id cache write failed");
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
/// distribute to cross-ID cache entries. Returns the final bytes with their `ETag`.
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
) -> ImageData {
    let bytes = Bytes::from(rendered);
    if !state.config.external_cache_only {
        if let Err(e) = state.title_sweeps.write(cache_path, bytes.clone()).await {
            tracing::warn!(cache_key, error = %e, "failed to write image to disk cache");
        }
    }
    if let Err(e) = cache::upsert_meta_db(&state.db, cache_key, release_date, image_type).await {
        tracing::warn!(cache_key, error = %e, "failed to upsert cache meta DB");
    }
    spawn_cross_id_cache(state, cross_ids, id_type, cache_suffix, image_type, bytes.clone());
    bytes.into()
}

/// Check in-memory and filesystem caches for a cached image, triggering a
/// background refresh when the entry is stale.  Returns the in-memory entry on a
/// cache hit, `Ok(None)` on miss. The date is kept with the
/// in-memory entry, so a memory hit normally needs no database read.
///
/// `on_stale` is called when a stale entry is found — it should spawn a
/// background refresh task.
async fn check_caches(
    state: &AppState,
    cache_key: &str,
    cache_path: &std::path::Path,
    on_stale: impl Fn(&AppState, &str, &std::path::Path),
) -> Result<Option<MemCacheEntry>, AppError> {
    // Check in-memory cache
    if let Some(mut entry) = state.image_mem_cache.get(cache_key).await {
        if !state.config.external_cache_only
            && entry.last_checked.elapsed() >= std::time::Duration::from_secs(60)
        {
            // Keep the known date if the read fails: a busy database must not make
            // an old, settled title look like one with no release date.
            if let Ok(row) = cache::try_read_meta_db(&state.db, cache_key).await {
                entry.release_date = row.and_then(|m| m.release_date).map(Into::into);
            }
            let stale_secs = cache::compute_stale_secs(
                entry.release_date.as_deref(),
                state.config.ratings_min_stale_secs,
                state.config.ratings_max_age_secs,
            );
            if !state.title_sweeps.is_purged(cache_path) && cache::is_stale(cache_path, stale_secs).await {
                on_stale(state, cache_key, cache_path);
            }
            entry.last_checked = Instant::now();
            state.image_mem_cache.insert(cache_key.to_string(), entry.clone()).await;
        }
        return Ok(Some(entry));
    }

    // No filesystem cache when external_cache_only — no files or metadata on disk
    if state.config.external_cache_only {
        return Ok(None);
    }

    // Check filesystem cache
    let row = cache::read_meta_db(&state.db, cache_key).await;
    let address_known = row.as_ref().is_some_and(|m| m.cdn_settings_id.is_some());
    let release_date = row.and_then(|m| m.release_date);
    let stale_secs = cache::compute_stale_secs(
        release_date.as_deref(),
        state.config.ratings_min_stale_secs,
        state.config.ratings_max_age_secs,
    );
    if let Some(entry) = state.title_sweeps.read(cache_path, stale_secs).await {
        if entry.is_stale {
            on_stale(state, cache_key, cache_path);
        }
        let entry = MemCacheEntry {
            address_known: Arc::new(AtomicBool::new(address_known)),
            ..MemCacheEntry::new(entry.bytes.into(), release_date.as_deref())
        };
        state.image_mem_cache.insert(cache_key.to_string(), entry.clone()).await;
        return Ok(Some(entry));
    }

    Ok(None)
}

/// What is needed to look for an image in the caches, or refresh it.
struct ImageRequest<'a> {
    state: &'a AppState,
    kind: cache::ImageType,
    id_type: IdType,
    id_value: &'a str,
    /// Token between the ID and the settings in the cache key.
    variant: &'a str,
    settings: &'a RenderSettings,
    ratings_limit: i32,
    image_size: Option<ImageSize>,
}

/// Where an image is cached. This depends on the badges it shows.
#[derive(Clone)]
struct CacheSlot {
    key: String,
    path: std::path::PathBuf,
    /// Everything after the ID, variant included. The image's own key and its
    /// copies under the title's other IDs are both built from it, so they can't
    /// differ in anything but the ID.
    suffix: Arc<str>,
}

/// Whether a title lookup failed because of an outage, rather than because of the
/// request or because there is no such title.
fn is_outage(error: &AppError) -> bool {
    !matches!(error, AppError::IdNotFound(_) | AppError::BadRequest(_) | AppError::InvalidIdType(_))
}

impl ImageRequest<'_> {
    /// Key of the title in `available_ratings`.
    fn id_key(&self) -> String {
        format!("{}/{}", self.id_type.as_str(), self.id_value)
    }

    fn slot(&self, ratings_suffix: &str) -> Result<CacheSlot, AppError> {
        let id_type = self.id_type.as_str();
        let suffix = settings_cache_suffix_with_ratings(self.settings, self.kind, self.image_size, ratings_suffix);
        let suffix: Arc<str> = format!("{}{suffix}", self.variant).into();
        let cache_value = format!("{}{suffix}", self.id_value);
        let path = cache::typed_cache_path(&self.state.config.cache_dir, self.kind, id_type, &cache_value)?;
        Ok(CacheSlot { key: format!("{id_type}/{cache_value}"), path, suffix })
    }

    fn slot_for_sources(&self, sources: &str) -> Result<CacheSlot, AppError> {
        self.slot(&ratings::badges_suffix_from_available(
            sources,
            &self.settings.ratings_order,
            &self.settings.ratings_exclude,
            self.ratings_limit,
        ))
    }

    /// The cached image, which is refreshed in the background if it is stale.
    async fn cached(&self, slot: &CacheSlot) -> Result<Option<MemCacheEntry>, AppError> {
        check_caches(self.state, &slot.key, &slot.path, |_, _, _| self.spawn_refresh(slot, true)).await
    }

    /// The cached image for a title with these rating sources.
    async fn cached_for_sources(&self, sources: &str) -> Result<Option<Served>, AppError> {
        let slot = self.slot_for_sources(sources)?;
        Ok(self.cached(&slot).await?.map(|entry| Served::new(entry, slot.key)))
    }

    /// The rating sources the title is known to have, which tell where its image is
    /// cached. Without ratings that doesn't depend on them, so nothing is looked up.
    async fn known_ratings(&self) -> Option<StoredRatings> {
        if self.ratings_limit == 0 {
            return Some(StoredRatings { sources: String::new(), is_expired: false });
        }
        read_available_ratings_cached(self.state, &self.id_key()).await
    }

    /// The cached image for the sources that the title is known to have. If those have
    /// expired, the title is looked up again in the background: the image may still
    /// count as fresh, and nothing else would notice that the title has other sources.
    async fn cached_for_known(&self, known: &StoredRatings) -> Result<Option<Served>, AppError> {
        let slot = self.slot_for_sources(&known.sources)?;
        let Some(entry) = self.cached(&slot).await? else {
            return Ok(None);
        };
        // The refresh of a stale image looks up the title too.
        if known.is_expired && !self.state.refresh_locks.contains_key(&slot.key) {
            self.spawn_refresh(&slot, false);
        }
        Ok(Some(Served::new(entry, slot.key)))
    }

    /// [`refresh`](Self::refresh) in the background, unless that is under way: for this
    /// image if it is stale, else for any image of the title.
    fn spawn_refresh(&self, slot: &CacheSlot, is_stale: bool) {
        let lock_key = if is_stale { slot.key.clone() } else { format!("ratings/{}", self.id_key()) };
        let Self { kind, id_type, ratings_limit, image_size, .. } = *self;
        let (state, slot, settings) = (self.state.clone(), slot.clone(), self.settings.clone());
        let (id_value, variant) = (self.id_value.to_string(), self.variant.to_string());
        spawn_locked(self.state, lock_key, async move {
            let request = ImageRequest {
                state: &state,
                kind,
                id_type,
                id_value: &id_value,
                variant: &variant,
                settings: &settings,
                ratings_limit,
                image_size,
            };
            request.refresh(&slot, is_stale).await;
        });
    }

    /// Look up the title again, store its rating sources, and render the image if it
    /// is stale or shows other badges than it should now. On an error the cached image
    /// and the stored sources stay as they are, and a later request tries again.
    async fn refresh(&self, slot: &CacheSlot, is_stale: bool) {
        let id_key = self.id_key();
        // Another refresh may have finished since the request read the sources.
        let is_due = is_stale || self.state.available_ratings_cache.get(&id_key).await.is_some_and(|e| e.is_expired);
        if !is_due {
            return;
        }
        tracing::info!(key = %slot.key, is_stale, "background refresh started");
        let is_gone = match self.try_refresh(slot, is_stale).await {
            Ok(is_gone) => is_gone,
            // The failure itself was logged, and until the provider is asked again
            // this happens at every staleness check of every image it affects.
            Err(e @ AppError::RatingsIncomplete) => {
                tracing::debug!(key = %slot.key, "background refresh skipped: {e}");
                false
            }
            Err(e) => {
                tracing::error!(key = %slot.key, error = %e, "background refresh failed");
                false
            }
        };
        // Sources that are still marked as expired were not replaced. Use them like
        // current ones until the entry leaves memory, so that not every request asks a
        // service that is down. A title that is gone has none, and requests for it are
        // to be told so. An entry that was purged meanwhile is not brought back.
        self.state
            .available_ratings_cache
            .entry(id_key)
            .and_compute_with(|entry| {
                std::future::ready(match entry.map(|e| e.into_value()) {
                    Some(e) if e.is_expired => Op::Put(AvailableRatingsEntry {
                        sources: e.sources.filter(|_| !is_gone),
                        is_expired: false,
                        persisted: e.persisted,
                    }),
                    _ => Op::Nop,
                })
            })
            .await;
    }

    /// Returns whether the title turned out not to exist any more, or not to be an
    /// episode although one was asked for.
    async fn try_refresh(&self, old: &CacheSlot, is_stale: bool) -> Result<bool, AppError> {
        let Self { state, kind, id_type, id_value, settings, ratings_limit, .. } = *self;
        let preference = match kind {
            cache::ImageType::Episode => ResolvePreference::Episode,
            _ => ResolvePreference::Series,
        };
        let skip_ratings = ratings_limit == 0;
        let found = resolve_with_ratings(state, id_type, id_value, preference, skip_ratings).await.and_then(|found| {
            // An ID that no longer stands for an episode is like one that is gone.
            if kind == cache::ImageType::Episode {
                require_episode(&found.0, id_value)?;
            }
            Ok(found)
        });
        let (resolved, ratings_result, cross_ids) = match found {
            Ok(found) => found,
            Err(e) if is_outage(&e) => return Err(e),
            Err(e) => {
                tracing::warn!(key = %old.key, error = %e, "title to refresh no longer exists");
                return Ok(true);
            }
        };
        let id_key = self.id_key();
        if !skip_ratings && keep_better_ratings(state, &id_key, &ratings_result).await?.is_some() {
            return Err(AppError::RatingsIncomplete);
        }
        let sources = ratings::available_sources_string(&ratings_result.badges);
        let badges = ratings::apply_rating_preferences(ratings_result.badges, &settings.ratings_order, &settings.ratings_exclude, ratings_limit);
        let new = self.slot(&ratings::badges_cache_suffix(&badges))?;
        let release_date = cross_ids.release_date.as_deref();
        let store = || async {
            if !skip_ratings {
                upsert_available_ratings_cached(state, &id_key, &sources, release_date).await;
            }
        };

        // With other badges the image has another key, which requests look for once the
        // new sources are stored. So they are stored last: until the new image is
        // there, requests get the old one.
        let is_moved = new.key != old.key;
        if !is_moved {
            store().await;
        }
        let needs_render = if is_moved { !self.is_cached_fresh(&new, release_date).await } else { is_stale };
        if needs_render {
            let rendered = self.render(&resolved, badges, &cross_ids).await?;
            state.usage.record(kind, Outcome::BackgroundRender, None);
            let image = post_render_cache(state, rendered, &new.path, &new.key, release_date, kind, cross_ids.clone(), id_type, new.suffix.to_string()).await;
            insert_rendered(state, new.key, image, release_date).await;
        }
        if is_moved {
            store().await;
        }
        Ok(false)
    }

    /// Whether the image is cached and not due for a refresh.
    async fn is_cached_fresh(&self, slot: &CacheSlot, release_date: Option<&str>) -> bool {
        let config = &self.state.config;
        if config.external_cache_only {
            return self.state.image_mem_cache.contains_key(&slot.key);
        }
        let stale_secs = cache::compute_stale_secs(release_date, config.ratings_min_stale_secs, config.ratings_max_age_secs);
        !self.state.title_sweeps.is_purged(&slot.path) && cache::is_fresh(&slot.path, stale_secs).await
    }

    /// Render the image for a background refresh.
    async fn render(
        &self,
        resolved: &id::ResolvedId,
        badges: Vec<ratings::RatingBadge>,
        cross_ids: &CrossIdInfo,
    ) -> Result<Vec<u8>, AppError> {
        let Self { state, id_type, id_value, settings, image_size, .. } = *self;
        let lb_kind = match self.kind {
            cache::ImageType::Poster => {
                let (bytes, ..) =
                    generate_poster_with_source(state, resolved, badges, cross_ids, settings, image_size, FanartInput::Try).await?;
                return Ok(bytes);
            }
            cache::ImageType::Episode => return generate_episode(state, resolved, badges, settings, image_size).await,
            cache::ImageType::Logo => LogoBackdropKind::Logo,
            cache::ImageType::Backdrop => LogoBackdropKind::Backdrop,
        };
        let (bytes, _) = generate_logo_backdrop(state, resolved, badges, settings, lb_kind, image_size, id_type, id_value, true).await?;
        Ok(bytes)
    }

    /// Answer a request whose title could not be looked up. If the reason is an
    /// outage rather than the request or the title, the image made with the stored
    /// sources is served, however old those are. Otherwise the error is returned.
    async fn cached_despite(&self, error: AppError) -> Result<Served, AppError> {
        // Without ratings the fast path has already looked for the only image.
        if !is_outage(&error) || self.ratings_limit == 0 {
            return Err(error);
        }
        let id_key = self.id_key();
        let Ok(Some(stored)) = cache::read_stored_ratings(&self.state.db, &id_key).await else {
            return Err(error);
        };
        let Ok(Some(served)) = self.cached_for_sources(&stored).await else {
            return Err(error);
        };
        tracing::warn!(key = %id_key, error = %error, "title lookup failed, serving the cached image");
        // So that the next requests don't wait for the failing lookup.
        keep_stored_ratings(self.state, &id_key, &stored).await;
        Ok(served)
    }
}

pub async fn handle_inner(
    state: &AppState,
    id_type_str: &str,
    id_value_jpg: &str,
    mut settings: RenderSettings,
    image_size: Option<ImageSize>,
) -> Result<Served, AppError> {
    let request_start = Instant::now();
    let id_type = IdType::parse(id_type_str)?;
    let id_value = id_value_jpg.strip_suffix(".jpg").unwrap_or(id_value_jpg);

    // Reject path traversal, null bytes, etc. before any network calls
    cache::validate_id_value(id_value)?;

    // Resolve "default" badge direction and style early, before cache key construction
    settings.resolve_poster_defaults();

    // Without a fanart client the fanart path can only ever fall back to TMDB,
    // so treat it as a TMDB request (same cache key) and keep the fast path.
    let use_fanart = settings.image_source.is_fanart() && state.fanart.is_some();
    let id_key = format!("{id_type_str}/{id_value}");
    let variant = tmdb_poster_variant(&settings.lang, settings.textless);
    let request = ImageRequest {
        state,
        kind: cache::ImageType::Poster,
        id_type,
        id_value,
        variant: &variant,
        settings: &settings,
        ratings_limit: settings.ratings_limit,
        image_size,
    };

    // Fast path (non-fanart): try to reconstruct the cache key from SQLite-stored
    // available sources, avoiding external API calls entirely on cache hits.
    if !use_fanart {
        let fast_path_start = Instant::now();
        if let Some(known) = request.known_ratings().await {
            let available_ratings_ms = fast_path_start.elapsed().as_millis() as u64;
            let cache_check_start = Instant::now();
            if let Some(served) = request.cached_for_known(&known).await? {
                let cache_check_ms = cache_check_start.elapsed().as_millis() as u64;
                let total_ms = request_start.elapsed().as_millis() as u64;
                if total_ms > SLOW_REQUEST_MS {
                    tracing::warn!(
                        id = %id_key,
                        total_ms,
                        available_ratings_ms,
                        cache_check_ms,
                        "slow poster request (fast path hit)"
                    );
                }
                return Ok(served);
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
        match resolve_with_ratings(state, id_type, id_value, ResolvePreference::Series, skip_ratings).await {
            Ok(found) => found,
            // The TMDB poster is not what was asked for, and a CDN could keep it
            // for months.
            Err(e) if use_fanart => return Err(e),
            Err(e) => return request.cached_despite(e).await,
        };
    let resolve_ms = resolve_start.elapsed().as_millis() as u64;

    // Persist available sources for future fast-path lookups (always write,
    // even with external_cache_only — this is an optimization index, not a
    // disk cache, and the fast path depends on it).
    // Skip when ratings are disabled: we have no real source data to store,
    // and writing "" would erase any previously cached good data.
    let kept_sources = if skip_ratings {
        None
    } else {
        // If the stored row can't be read, there is no known image to keep.
        store_available_ratings(state, &id_key, &ratings_result, cross_ids.release_date.as_deref()).await.unwrap_or_default()
    };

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
        match try_fanart_path(state, id_type_str, id_value, id_type, &resolved, &ratings_result, &cross_ids, &settings, image_size).await? {
            FanartPath::Served(served, outcome) => {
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
                return Ok(Served { release_date: cross_ids.release_date, ..served });
            }
            FanartPath::GenerationFailed(e) => fanart_gen_error = Some(e),
        }
    }

    // A provider failed: rather than an image with fewer badges, serve the one
    // from before if there is one.
    if let Some(ref sources) = kept_sources
        && let Some(served) = request.cached_for_sources(sources).await?
    {
        return Ok(Served { release_date: cross_ids.release_date, ..served });
    }

    // TMDB path (default, or fanart fallback)
    let settings = &settings;
    let badges = ratings::apply_rating_preferences(ratings_result.badges, &settings.ratings_order, &settings.ratings_exclude, settings.ratings_limit);
    let ratings_suffix = ratings::badges_cache_suffix(&badges);

    let slot = request.slot(&ratings_suffix)?;

    // Check caches (memory → filesystem)
    let release_date = cross_ids.release_date.clone();
    {
        let slow_cache_check_start = Instant::now();
        if let Some(entry) = request.cached(&slot).await? {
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
            return Ok(Served { release_date, ..Served::new(entry, slot.key) });
        }
    }
    let CacheSlot { key: cache_key, path: cache_path, suffix: cache_suffix } = slot;

    if let Some(e) = fanart_gen_error {
        return Err(e);
    }

    // Request coalescing — concurrent requests for the same poster share one generation
    let generate_start = Instant::now();
    let state2 = state.clone();
    let cache_key2 = cache_key.clone();
    let cache_path2 = cache_path.clone();
    let settings2 = settings.clone();
    // Finished moments ago for another request: no render to wait for.
    let is_done = state.image_inflight.contains_key(&cache_key);
    let image: ImageData = state
        .image_inflight
        .try_get_with(cache_key.clone(), async move {
            let (rendered, rd, _used_fanart, gen_cross_ids) =
                generate_poster_with_source(&state2, &resolved, badges, &cross_ids, &settings2, image_size, if use_fanart { FanartInput::Skip } else { FanartInput::Try }).await?;
            let image = post_render_cache(&state2, rendered, &cache_path2, &cache_key2, rd.as_deref(), cache::ImageType::Poster, gen_cross_ids, id_type, cache_suffix.to_string()).await;
            Ok::<_, AppError>(image)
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

    Ok(Served { rendered: !is_done, ..insert_rendered(state, cache_key, image, release_date.as_deref()).await })
}

/// Put a fresh render into the memory cache.
async fn insert_rendered(state: &AppState, cache_key: String, image: ImageData, release_date: Option<&str>) -> Served {
    let entry = MemCacheEntry::from_image(image, release_date);
    state.image_mem_cache.insert(cache_key.clone(), entry.clone()).await;
    Served { rendered: true, ..Served::new(entry, cache_key) }
}

/// Build a fanart cache key and filesystem path from a variant suffix (e.g. "_f_tl").
fn fanart_variant_paths(
    cache_dir: &str,
    id_type_str: &str,
    id_value: &str,
    variant: &str,
    suffix: &str,
) -> Result<(String, std::path::PathBuf), AppError> {
    let cache_key = format!("{id_type_str}/{id_value}{variant}{suffix}");
    let cache_path_base = format!("{id_value}{variant}{suffix}");
    let cache_path = cache::typed_cache_path(cache_dir, cache::ImageType::Poster, id_type_str, &cache_path_base)?;
    Ok((cache_key, cache_path))
}

/// Variant token for a fanart-preferred poster that had to fall back to TMDB art
/// (fanart had no match, or was unreachable). Longer than any valid `lang`
/// (max 5 chars), so it can never collide with a `_f_{lang}` variant.
pub(crate) const FANART_FALLBACK_VARIANT: &str = "_f_fallback";

/// Variant token for a fanart-preferred poster: which fanart art it shows, or
/// `None` for the TMDB fallback.
pub(crate) fn fanart_poster_variant(settings: &RenderSettings, art: Option<PosterMatch>) -> String {
    match art {
        Some(PosterMatch::Textless) => "_f_tl".to_string(),
        Some(PosterMatch::Language) => format!("_f_{}", settings.lang),
        None => format!("{FANART_FALLBACK_VARIANT}{}", tmdb_poster_variant(&settings.lang, settings.textless)),
    }
}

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
#[derive(Clone)]
struct FanartPosterCtx {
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
    fn textless_neg_key(&self) -> String {
        format!("{}_f_tl_neg", self.id_key())
    }
    fn lang_neg_key(&self) -> String {
        format!("{}_f_{}_neg", self.id_key(), self.settings.lang)
    }
    fn failure_key(&self) -> String {
        fanart_failure_key(&self.id_type_str, &self.id_value, "")
    }
    /// The fallback render depends on lang/textless (TMDB(lang) → TMDB(default)).
    fn fallback_variant(&self) -> String {
        fanart_poster_variant(&self.settings, None)
    }
    fn paths(&self, cache_dir: &str, variant: &str) -> Result<(String, std::path::PathBuf), AppError> {
        fanart_variant_paths(cache_dir, &self.id_type_str, &self.id_value, variant, &self.suffix)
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
    let fetch = fetch_fanart_poster(state, &ctx.resolved, &ctx.settings).await?;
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
) -> Result<Served, AppError> {
    let (rendered, rd, outcome, gen_cross_ids) = generate_poster_with_source(
        state, &ctx.resolved, ctx.badges.clone(), &ctx.cross_ids, &ctx.settings, ctx.image_size, fanart,
    )
    .await?;

    let variant = fanart_poster_variant(&ctx.settings, outcome.art());

    let (cache_key, cache_path) = ctx.paths(&state.config.cache_dir, &variant)?;
    let cache_suffix = format!("{variant}{}", ctx.suffix);
    let image = post_render_cache(state, rendered, &cache_path, &cache_key, rd.as_deref(), cache::ImageType::Poster, gen_cross_ids, ctx.id_type, cache_suffix).await;
    Ok(insert_rendered(state, cache_key, image, rd.as_deref()).await)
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
) -> Result<Served, AppError> {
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

/// Take the slot for `key`. Of any number of concurrent callers, only one gets it:
/// moka coalesces `or_insert_with`, but not `or_insert`.
fn take_lock(locks: &moka::sync::Cache<String, ()>, key: &str) -> bool {
    locks.entry_by_ref(key).or_insert_with(|| ()).is_fresh()
}

/// Take a `refresh_locks` slot for `lock_key` and run `job` in the background,
/// releasing the slot when it finishes. No-op if a job already holds the slot.
pub(crate) fn spawn_locked<F>(state: &AppState, lock_key: String, job: F)
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    if !take_lock(&state.refresh_locks, &lock_key) {
        return;
    }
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
        match regenerate_fanart_poster(&st, &ctx, try_fanart).await {
            Ok(_) => st.usage.record(cache::ImageType::Poster, Outcome::BackgroundRender, None),
            Err(e) => tracing::warn!(key = %key, error = %e, "background fanart poster regeneration failed"),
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
        match render_fanart_poster(&st, &ctx, FanartInput::Prefetched(fetch)).await {
            Ok(_) => st.usage.record(cache::ImageType::Poster, Outcome::BackgroundRender, None),
            Err(e) => tracing::error!(key = %key, error = %e, "background refresh failed"),
        }
    });
}

/// Result of [`try_fanart_path`].
enum FanartPath {
    Served(Served, FanartServed),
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
/// Accepts pre-resolved data from the caller to avoid duplicate resolve+fetch work.
async fn try_fanart_path(
    state: &AppState,
    id_type_str: &str,
    id_value: &str,
    id_type: IdType,
    resolved: &id::ResolvedId,
    ratings_result: &ratings::RatingsResult,
    cross_ids: &CrossIdInfo,
    settings: &RenderSettings,
    image_size: Option<ImageSize>,
) -> Result<FanartPath, AppError> {
    let badges = ratings::apply_rating_preferences(ratings_result.badges.clone(), &settings.ratings_order, &settings.ratings_exclude, settings.ratings_limit);
    let ratings_suffix = ratings::badges_cache_suffix(&badges);
    // Compute settings suffix once for all fanart variants
    let suffix = settings_cache_suffix_with_ratings(settings, cache::ImageType::Poster, image_size, &ratings_suffix);
    let ctx = FanartPosterCtx {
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
        variants_to_check.push("_f_tl".to_string());
    }
    if !lang_known_missing {
        variants_to_check.push(format!("_f_{}", settings.lang));
    }
    for variant in &variants_to_check {
        let (cache_key, cache_path) = ctx.paths(&state.config.cache_dir, variant)?;
        if let Some(entry) = check_caches(state, &cache_key, &cache_path, |s, k, _p| {
            spawn_fanart_variant_refresh(s, ctx.clone(), k.to_string());
        })
        .await?
        {
            return Ok(FanartPath::Served(Served::new(entry, cache_key), FanartServed::CacheHit));
        }
    }

    // 2. Cached fallback render — serve it now; retry fanart (or refresh a
    //    stale fallback) in the background.
    let (fb_key, fb_path) = ctx.paths(&state.config.cache_dir, &ctx.fallback_variant())?;
    let fb_hit = check_caches(state, &fb_key, &fb_path, |s, _k, _p| {
        spawn_fanart_poster_regen(s, ctx.clone(), !fanart_blocked);
    })
    .await?;
    if let Some(entry) = fb_hit {
        if !fanart_blocked {
            spawn_fanart_poster_regen(state, ctx, true);
        }
        return Ok(FanartPath::Served(Served::new(entry, fb_key), FanartServed::FallbackCacheHit));
    }

    // 3. Nothing cached — render now. Coalesced so a burst of requests for the
    //    same poster shares one fanart attempt and one render.
    let inflight_key = format!("{fb_key}#gen");
    let state2 = state.clone();
    // Which key was rendered is only known inside, to the request that renders. The
    // others waiting for it get the bytes alone.
    let rendered = Arc::new(OnceLock::new());
    let rendered2 = rendered.clone();
    let result = state
        .image_inflight
        .try_get_with(inflight_key.clone(), async move {
            let served = regenerate_fanart_poster(&state2, &ctx, !fanart_blocked).await?;
            let image = ImageData { bytes: served.bytes.clone(), etag: served.etag.clone() };
            let _ = rendered2.set(served);
            Ok(image)
        })
        .await
        .map_err(AppError::from_cached);
    // The render is already cached (memory + disk) under its real key, which is
    // what purges target. Don't let this coalescing entry outlive the request,
    // or a single-variant purge within image_inflight's TTL would be undone by
    // re-serving the purged bytes from here.
    state.image_inflight.invalidate(&inflight_key).await;
    match result {
        Ok(ImageData { bytes, etag }) => {
            let served = rendered.get().cloned().unwrap_or_else(|| Served {
                bytes,
                etag,
                release_date: None,
                cache_key: None,
                address_known: Default::default(),
                rendered: true,
            });
            Ok(FanartPath::Served(served, FanartServed::Generated))
        }
        Err(e) => {
            tracing::warn!(error = %e, "fanart poster generation failed");
            Ok(FanartPath::GenerationFailed(e))
        }
    }
}

/// Fetch the art for a logo or backdrop and render rating badges on top, outside
/// the request path: for a background refresh, or a render an admin asked for.
/// Also returns whether fanart was needed but failed, so that the image may show
/// other art than it should.
///
/// While fanart is failing it may still have the wanted logo. So a refresh then
/// gives up rather than replace the cached render with a logo in another language.
/// An admin has no other image to see, and gets what a request would.
async fn generate_logo_backdrop(
    state: &AppState,
    resolved: &id::ResolvedId,
    badges: Vec<ratings::RatingBadge>,
    settings: &RenderSettings,
    lb_kind: LogoBackdropKind,
    image_size: Option<ImageSize>,
    id_type: IdType,
    id_value: &str,
    is_refresh: bool,
) -> Result<(Vec<u8>, bool), AppError> {
    let fanart = state.fanart.as_ref();

    let kind: cache::ImageType = lb_kind.into();
    let lang = match kind {
        cache::ImageType::Backdrop => "",
        _ => &settings.lang,
    };
    // Logos/backdrops never use textless
    let textless = false;

    let label = kind.label();
    let not_found = || AppError::IdNotFound(format!("no {label} available"));

    // Use the same primary/fallback pattern as the generation path
    let fanart_is_primary = settings.image_source.is_fanart() && fanart.is_some();
    let failure_key = fanart_failure_key(id_type.as_str(), id_value, kind.kind_prefix());
    let fanart_failed = AtomicBool::new(false);
    let fetch_fanart = || async {
        let fc = fanart?;
        if !is_refresh && state.fanart_failed.get(&failure_key).await.is_some() {
            fanart_failed.store(true, std::sync::atomic::Ordering::Relaxed);
            return None;
        }
        let fetch = fetch_fanart_image(fc, &state.tmdb, &state.fanart_cache, resolved, lang, textless, kind, &state.config.cache_dir, state.config.external_cache_only).await;
        if matches!(fetch, FanartFetch::Failed) {
            fanart_failed.store(true, std::sync::atomic::Ordering::Relaxed);
            if !is_refresh {
                // So that the fallback below doesn't wait for it again.
                state.fanart_failed.insert(failure_key.clone(), ()).await;
            }
        }
        fetch.found().map(|r| r.bytes)
    };
    let fetch_tmdb = || try_tmdb_logo_backdrop(state, resolved, kind, lang, textless, image_size);
    let mut image_bytes = if fanart_is_primary { fetch_fanart().await } else { fetch_tmdb().await };
    if image_bytes.is_none() {
        image_bytes = if fanart_is_primary { fetch_tmdb().await } else { fetch_fanart().await };
    }
    let mut fanart_failed = fanart_failed.into_inner();
    if image_bytes.is_none() && kind == cache::ImageType::Logo && !(is_refresh && fanart_failed) {
        image_bytes = try_logo_fallback(state, resolved, lang, fanart_is_primary, &failure_key, image_size).await;
        // It can also fail during the fallback.
        if state.fanart_failed.get(&failure_key).await.is_some() {
            fanart_failed = true;
            if is_refresh {
                image_bytes = None;
            }
        }
    }
    let image_bytes = image_bytes.ok_or_else(not_found)?;

    let params = LbRenderParams::from_settings(lb_kind, settings);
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
        LogoBackdropKind::Logo => generate::generate_logo(image_bytes, badges, state.font.clone(), params.badge_style, params.label_style, params.appearance, state.render_semaphore.clone(), target_width, badge_scale).await?,
        LogoBackdropKind::Backdrop => generate::generate_backdrop(image_bytes, badges, state.font.clone(), state.config.image_quality, params.position, params.badge_style, params.label_style, params.appearance, params.badge_direction, state.render_semaphore.clone(), target_width, badge_scale, params.badge_size, params.edge_inset_x, params.edge_inset_y).await?,
    };

    Ok((bytes, fanart_failed))
}

/// Fetch the base image for an episode and render rating badges on top.
///
/// Shared by `handle_episode_inner` (request path) and `ImageRequest::render`
/// (background refresh) so that sizing, badge-scale, TMDB-fetch, and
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

impl FanartOutcome {
    /// The fanart art that was used, if any.
    fn art(self) -> Option<PosterMatch> {
        match self {
            FanartOutcome::Found(tier) => Some(tier),
            FanartOutcome::NoArt | FanartOutcome::Failed | FanartOutcome::NotAttempted => None,
        }
    }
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
    ) -> Option<FanartFetch> {
        match self {
            FanartInput::Skip => None,
            FanartInput::Prefetched(f) => Some(f),
            FanartInput::Try => Some(fetch_fanart_poster(state, resolved, settings).await?),
        }
    }
}

/// Fetch the fanart poster for these settings; `None` when no fanart client.
async fn fetch_fanart_poster(
    state: &AppState,
    resolved: &id::ResolvedId,
    settings: &RenderSettings,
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
            cache::ImageType::Poster,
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
        let fr = fanart.resolve(state, resolved, settings).await;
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
            fanart.resolve(state, resolved, settings).await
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
        // which does not call fanart functions.
        MediaType::Tv | MediaType::Episode => {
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
        cache::ImageType::Poster | cache::ImageType::Episode => &images.posters,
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
    let candidates = select_images_for_kind(&images, kind);

    let Some((selected, match_tier)) = FanartClient::select_image(candidates, lang, textless) else {
        return FanartFetch::NoArt;
    };
    match download_fanart_asset(fanart, selected, kind, cache_dir, external_cache_only).await {
        FanartAsset::Bytes(bytes) => FanartFetch::Found(FanartResult { bytes, match_tier }),
        FanartAsset::Unusable => FanartFetch::NoArt,
        FanartAsset::Failed => FanartFetch::Failed,
    }
}

/// Outcome of [`download_fanart_asset`].
enum FanartAsset {
    Bytes(Vec<u8>),
    /// Permanently unavailable (dead URL, invalid asset id).
    Unusable,
    /// Transient download failure.
    Failed,
}

/// Read a selected fanart asset from the base cache, downloading it on a miss.
async fn download_fanart_asset(
    fanart: &FanartClient,
    selected: &FanartPoster,
    kind: cache::ImageType,
    cache_dir: &str,
    external_cache_only: bool,
) -> FanartAsset {
    let url = &selected.url;

    // Try to serve from base fanart cache
    let Ok(base_path) = cache::base_fanart_path(cache_dir, &selected.id, kind.ext()) else {
        // Unusable asset id — treat like no art rather than retrying it.
        return FanartAsset::Unusable;
    };

    let bytes = match cache::read(&base_path, 0).await {
        Some(entry) => entry.bytes,
        None => {
            let start = Instant::now();
            match fanart.fetch_poster_bytes(url).await {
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
                    return if permanent { FanartAsset::Unusable } else { FanartAsset::Failed };
                }
            }
        }
    };

    FanartAsset::Bytes(bytes)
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


/// An image made again by [`render_from_key`].
pub struct Rendered {
    pub bytes: Bytes,
    /// The cache value the image belongs under. It differs from the original one if
    /// other rating sources are available now, or a fanart poster uses another kind
    /// of artwork. Rating values and the artwork itself can differ in any case.
    pub cache_value: String,
    /// Fanart failed, so the image may show other art than it should.
    pub fanart_failed: bool,
}

/// Render an image again from what its cache key says, for the admin pages.
///
/// Nothing is written to the database: looking at an image must not make it seem
/// newly requested.
pub async fn render_from_key(
    state: &AppState,
    kind: cache::ImageType,
    id_type: IdType,
    key: ParsedKey<'_>,
) -> Result<Rendered, AppError> {
    let ParsedKey { title_id, mut settings, image_size, fanart_fallback } = key;
    let image_size = Some(image_size);
    let (preference, ratings_limit) = match kind {
        cache::ImageType::Poster => (ResolvePreference::Series, settings.ratings_limit),
        cache::ImageType::Logo => (ResolvePreference::Series, settings.logo_ratings_limit),
        cache::ImageType::Backdrop => (ResolvePreference::Series, settings.backdrop_ratings_limit),
        cache::ImageType::Episode => (ResolvePreference::Episode, settings.episode_ratings_limit),
    };
    let (resolved, ratings_result, cross_ids) =
        resolve_with_ratings(state, id_type, title_id, preference, ratings_limit == 0).await?;
    let badges = ratings::apply_rating_preferences(ratings_result.badges, &settings.ratings_order, &settings.ratings_exclude, ratings_limit);
    let ratings_suffix = ratings::badges_cache_suffix(&badges);

    let (bytes, variant, fanart_failed) = match kind {
        cache::ImageType::Poster => {
            settings.resolve_poster_defaults();
            let fanart = if fanart_fallback { FanartInput::Skip } else { FanartInput::Try };
            let (bytes, _, outcome, _) =
                generate_poster_with_source(state, &resolved, badges, &cross_ids, &settings, image_size, fanart).await?;
            let variant = if settings.image_source.is_fanart() {
                fanart_poster_variant(&settings, outcome.art())
            } else {
                tmdb_poster_variant(&settings.lang, settings.textless)
            };
            (bytes, variant, outcome == FanartOutcome::Failed)
        }
        cache::ImageType::Logo | cache::ImageType::Backdrop => {
            let lb_kind = if kind == cache::ImageType::Logo { LogoBackdropKind::Logo } else { LogoBackdropKind::Backdrop };
            let (bytes, fanart_failed) =
                generate_logo_backdrop(state, &resolved, badges, &settings, lb_kind, image_size, id_type, title_id, false).await?;
            (bytes, logo_backdrop_variant(&settings, lb_kind), fanart_failed)
        }
        cache::ImageType::Episode => {
            require_episode(&resolved, title_id)?;
            settings.resolve_episode_defaults();
            (generate_episode(state, &resolved, badges, &settings, image_size).await?, String::new(), false)
        }
    };
    let suffix = settings_cache_suffix_with_ratings(&settings, kind, image_size, &ratings_suffix);
    Ok(Rendered { bytes: bytes.into(), cache_value: format!("{title_id}{variant}{suffix}"), fanart_failed })
}

/// Build a cache key variant for TMDB poster language/textless combinations.
///
/// The default case (`lang=en, textless=false`) returns an empty string for
/// backward compatibility — existing cache keys are unchanged.
pub(crate) fn tmdb_poster_variant(lang: &str, textless: bool) -> String {
    match (lang == "en", textless) {
        (true, false)  => String::new(),
        (true, true)   => "_t_tl".into(),
        (false, false) => format!("_t_{lang}"),
        (false, true)  => format!("_t_{lang}_tl"),
    }
}

/// TMDB API path segment for a title.
fn tmdb_media_type(resolved: &id::ResolvedId) -> &'static str {
    match resolved.media_type {
        MediaType::Movie => "movie",
        // Episode included for exhaustiveness — episodes are served by
        // `handle_episode_inner`, which does not use TMDB images API lookups.
        MediaType::Tv | MediaType::Episode => "tv",
    }
}

/// Fetch TMDB images metadata (cached) for `lang`, or for every language when
/// `lang` is `None`.
async fn get_tmdb_images_cached(
    state: &AppState,
    resolved: &id::ResolvedId,
    lang: Option<&str>,
) -> Option<std::sync::Arc<crate::services::tmdb::TmdbImagesResponse>> {
    let mt = tmdb_media_type(resolved);
    let cache_key = format!("{mt}:{}:{}", resolved.tmdb_id, lang.map_or("*", lang_base));
    let tmdb = state.tmdb.clone();
    let tmdb_id = resolved.tmdb_id;
    let lang = lang.map(str::to_string);
    match state
        .tmdb_images_cache
        .try_get_with(cache_key, async move {
            let imgs = tmdb.get_images(mt, tmdb_id, lang.as_deref()).await?;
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
    let tmdb_images = get_tmdb_images_cached(state, resolved, Some(lang)).await?;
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
    let tmdb_images = get_tmdb_images_cached(state, resolved, Some(lang)).await?;
    let candidates = match kind {
        cache::ImageType::Logo => &tmdb_images.logos,
        cache::ImageType::Backdrop => &tmdb_images.backdrops,
        // Episode included for exhaustiveness — episodes don't use TMDB images API.
        cache::ImageType::Poster | cache::ImageType::Episode => &tmdb_images.posters,
    };
    let selected = crate::services::tmdb::TmdbClient::select_image(candidates, lang, textless)?;
    fetch_tmdb_image(state, &selected.file_path, image_size).await
}

/// Download a TMDB image, or `None` if that fails or we can't decode it.
async fn fetch_tmdb_image(state: &AppState, file_path: &str, image_size: Option<ImageSize>) -> Option<Vec<u8>> {
    let size = resolve_image_size(image_size).tmdb_size();
    let bytes = state.tmdb.fetch_image_bytes(file_path, size).await.ok()?;
    if !image::guess_format(&bytes).is_ok_and(|f| f.reading_enabled()) {
        tracing::warn!(file_path, "TMDB image is not in a supported format, skipping");
        return None;
    }
    Some(bytes)
}

/// Last resort for logos, once neither source yielded one in the requested
/// language: TMDB's English logo, then one in the title's original language
/// from either source, then the top-ranked one in any language (issue #92).
/// At each step the preferred source goes first.
async fn try_logo_fallback(
    state: &AppState,
    resolved: &id::ResolvedId,
    lang: &str,
    fanart_is_primary: bool,
    fanart_failure_key: &str,
    image_size: Option<ImageSize>,
) -> Option<Vec<u8>> {
    // Already tried if the requested language was English.
    if lang != "en" {
        let english = try_tmdb_logo_backdrop(state, resolved, cache::ImageType::Logo, "en", false, image_size).await;
        if english.is_some() {
            return english;
        }
    }
    let original = OriginalLanguage { state, resolved, lang: tokio::sync::OnceCell::new() };
    for original_only in [true, false] {
        for use_fanart in [fanart_is_primary, !fanart_is_primary] {
            let original = original_only.then_some(&original);
            let bytes = if use_fanart {
                try_fanart_logo_any_language(state, resolved, lang, original, fanart_failure_key).await
            } else {
                try_tmdb_logo_any_language(state, resolved, lang, original, image_size).await
            };
            if bytes.is_some() {
                return bytes;
            }
        }
    }
    None
}

/// A title's original language, looked up at most once and only when needed.
struct OriginalLanguage<'a> {
    state: &'a AppState,
    resolved: &'a id::ResolvedId,
    lang: tokio::sync::OnceCell<Option<String>>,
}

impl OriginalLanguage<'_> {
    /// `None` if TMDB doesn't list one or the lookup fails (logged).
    async fn get(&self) -> Option<&str> {
        self.lang
            .get_or_init(|| async {
                let tmdb_id = self.resolved.tmdb_id;
                self.state
                    .tmdb
                    .get_original_language(tmdb_media_type(self.resolved), tmdb_id)
                    .await
                    .unwrap_or_else(|e| {
                        tracing::warn!(tmdb_id, error = %e, "failed to look up original language");
                        None
                    })
            })
            .await
            .as_deref()
    }
}

/// TMDB's top-ranked logo: in the `original` language if given, else in any.
async fn try_tmdb_logo_any_language(
    state: &AppState,
    resolved: &id::ResolvedId,
    lang: &str,
    original: Option<&OriginalLanguage<'_>>,
    image_size: Option<ImageSize>,
) -> Option<Vec<u8>> {
    use crate::services::tmdb::TmdbClient;

    let images = get_tmdb_images_cached(state, resolved, None).await?;
    // A logo in the requested language or English exists but couldn't be
    // fetched: don't cache a foreign one in its place.
    if images.logos.is_empty() || TmdbClient::select_image(&images.logos, lang, false).is_some() {
        return None;
    }
    let only_lang = match original {
        Some(original) => Some(original.get().await?),
        None => None,
    };
    let selected = TmdbClient::select_top_ranked(&images.logos, only_lang)?;
    fetch_tmdb_image(state, &selected.file_path, image_size).await
}

/// Like [`try_tmdb_logo_any_language`], for fanart.tv.
async fn try_fanart_logo_any_language(
    state: &AppState,
    resolved: &id::ResolvedId,
    lang: &str,
    original: Option<&OriginalLanguage<'_>>,
    failure_key: &str,
) -> Option<Vec<u8>> {
    let fanart = state.fanart.as_ref()?;
    if state.fanart_failed.get(failure_key).await.is_some() {
        return None;
    }
    let Ok(images) = fetch_fanart_images(fanart, &state.tmdb, &state.fanart_cache, resolved).await else {
        state.fanart_failed.insert(failure_key.to_string(), ()).await;
        return None;
    };
    let images = images?;
    // As for TMDB: the wanted logo exists but couldn't be fetched.
    if images.logos.is_empty() || FanartClient::select_image(&images.logos, lang, false).is_some() {
        return None;
    }
    let only_lang = match original {
        Some(original) => Some(original.get().await?),
        None => None,
    };
    let selected = FanartClient::select_top_ranked(&images.logos, only_lang)?;
    match download_fanart_asset(fanart, selected, cache::ImageType::Logo, &state.config.cache_dir, state.config.external_cache_only).await {
        FanartAsset::Bytes(bytes) => Some(bytes),
        FanartAsset::Unusable => None,
        FanartAsset::Failed => {
            state.fanart_failed.insert(failure_key.to_string(), ()).await;
            None
        }
    }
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

/// The episode endpoint only serves episodes — reject movies and series.
fn require_episode(resolved: &id::ResolvedId, id_value: &str) -> Result<(), AppError> {
    if resolved.media_type != MediaType::Episode {
        return Err(AppError::BadRequest(format!(
            "{id_value} is a {}, not an episode — use the /{}-default/ endpoint instead",
            match resolved.media_type {
                MediaType::Movie => "movie",
                MediaType::Tv => "series",
                MediaType::Episode => unreachable!(),
            },
            match resolved.media_type {
                MediaType::Movie => "poster",
                MediaType::Tv => "poster",
                MediaType::Episode => unreachable!(),
            },
        )));
    }
    Ok(())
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
) -> Result<Served, AppError> {
    let id_type = id::IdType::parse(id_type_str)?;
    let id_value = id_value_jpg.strip_suffix(".jpg").unwrap_or(id_value_jpg);
    cache::validate_id_value(id_value)?;

    // Resolve episode-specific defaults
    settings.resolve_episode_defaults();

    let id_key = format!("{id_type_str}/{id_value}");
    let request = ImageRequest {
        state,
        kind: cache::ImageType::Episode,
        id_type,
        id_value,
        variant: "",
        settings: &settings,
        ratings_limit: settings.episode_ratings_limit,
        image_size,
    };

    // Fast path: try to reconstruct the cache key from SQLite-stored available
    // sources, avoiding external API calls entirely on cache hits.
    if let Some(known) = request.known_ratings().await
        && let Some(served) = request.cached_for_known(&known).await?
    {
        return Ok(served);
    }

    // Slow path: resolve ID and fetch ratings (no episode uplift — this IS the episode endpoint)
    let skip_ratings = settings.episode_ratings_limit == 0;
    let (resolved, ratings_result, cross_ids) =
        match resolve_with_ratings(state, id_type, id_value, ResolvePreference::Episode, skip_ratings).await {
            Ok(found) => found,
            Err(e) => return request.cached_despite(e).await,
        };

    require_episode(&resolved, id_value)?;

    // Persist available sources for fast-path lookups.
    let kept_sources = if skip_ratings {
        None
    } else {
        // If the stored row can't be read, there is no known image to keep.
        store_available_ratings(state, &id_key, &ratings_result, cross_ids.release_date.as_deref()).await.unwrap_or_default()
    };

    // A provider failed: rather than an image with fewer badges, serve the one
    // from before if there is one.
    if let Some(ref sources) = kept_sources
        && let Some(served) = request.cached_for_sources(sources).await?
    {
        return Ok(Served { release_date: cross_ids.release_date, ..served });
    }

    let badges = ratings::apply_rating_preferences(ratings_result.badges, &settings.ratings_order, &settings.ratings_exclude, settings.episode_ratings_limit);
    let ratings_suffix = ratings::badges_cache_suffix(&badges);
    let slot = request.slot(&ratings_suffix)?;

    // Check caches (memory → filesystem) — may hit now if fast-path suffix
    // differed from actual badges (e.g. a rating source appeared/disappeared).
    let release_date = cross_ids.release_date.clone();
    if let Some(entry) = request.cached(&slot).await? {
        return Ok(Served { release_date, ..Served::new(entry, slot.key) });
    }
    let CacheSlot { key: cache_key, path: cache_path, suffix: cache_suffix } = slot;

    // Request coalescing — concurrent requests for the same episode share one generation
    let rd = release_date.clone();
    let state2 = state.clone();
    let cache_path2 = cache_path.clone();
    let cache_key2 = cache_key.clone();
    let settings2 = settings.clone();
    // Finished moments ago for another request: no render to wait for.
    let is_done = state.image_inflight.contains_key(&cache_key);
    let image: ImageData = state
        .image_inflight
        .try_get_with(cache_key.clone(), async move {
            let rendered = generate_episode(&state2, &resolved, badges, &settings2, image_size).await?;
            let image = post_render_cache(&state2, rendered, &cache_path2, &cache_key2, rd.as_deref(), cache::ImageType::Episode, cross_ids, id_type, cache_suffix.to_string()).await;
            Ok::<_, AppError>(image)
        })
        .await
        .map_err(AppError::from_cached)?;
    Ok(Served { rendered: !is_done, ..insert_rendered(state, cache_key, image, release_date.as_deref()).await })
}

/// Cache key variant for a logo or backdrop: the kind, the preferred source and,
/// for logos, the language.
pub(crate) fn logo_backdrop_variant(settings: &RenderSettings, lb_kind: LogoBackdropKind) -> String {
    let source_prefix = if settings.image_source.is_fanart() { "_f" } else { "_t" };
    match lb_kind {
        LogoBackdropKind::Logo => format!("_l{source_prefix}_{}", settings.lang),
        LogoBackdropKind::Backdrop => format!("_b{source_prefix}"),
    }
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
) -> Result<Served, AppError> {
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

    let variant = logo_backdrop_variant(settings, lb_kind);
    let image_type: cache::ImageType = lb_kind.into();

    let id_key = format!("{id_type_str}/{id_value}");
    let request = ImageRequest {
        state,
        kind,
        id_type,
        id_value,
        variant: &variant,
        settings,
        ratings_limit: type_ratings_limit,
        image_size,
    };

    // Fast path: try to reconstruct the cache key from SQLite-stored available
    // sources, avoiding external API calls on cache hits.
    if let Some(known) = request.known_ratings().await
        && let Some(served) = request.cached_for_known(&known).await?
    {
        return Ok(served);
    }

    // Slow path: resolve ID and fetch ratings. Episodes are uplifted to
    // their parent series — logos/backdrops don't apply to episodes.
    let skip_ratings = type_ratings_limit == 0;
    let resolve_start = Instant::now();
    let (resolved, ratings_result, cross_ids) =
        match resolve_with_ratings(state, id_type, id_value, ResolvePreference::Series, skip_ratings).await {
            Ok(found) => found,
            Err(e) => return request.cached_despite(e).await,
        };
    let resolve_ms = resolve_start.elapsed().as_millis() as u64;

    // Persist available sources for future fast-path lookups (always write,
    // even with external_cache_only — this is an optimization index, not a
    // disk cache, and the fast path depends on it).
    // Skip when ratings are disabled: no real source data to store.
    let kept_sources = if skip_ratings {
        None
    } else {
        // If the stored row can't be read, there is no known image to keep.
        store_available_ratings(state, &id_key, &ratings_result, cross_ids.release_date.as_deref()).await.unwrap_or_default()
    };

    // A provider failed: rather than an image with fewer badges, serve the one
    // from before if there is one.
    if let Some(ref sources) = kept_sources
        && let Some(served) = request.cached_for_sources(sources).await?
    {
        return Ok(Served { release_date: cross_ids.release_date, ..served });
    }

    let badges = ratings::apply_rating_preferences(ratings_result.badges, &settings.ratings_order, &settings.ratings_exclude, type_ratings_limit);
    let ratings_suffix = ratings::badges_cache_suffix(&badges);

    let slot = request.slot(&ratings_suffix)?;

    // Check caches (memory → filesystem) — may hit if SQLite was stale but
    // the correct cache entry already exists under the updated key.
    if let Some(entry) = request.cached(&slot).await? {
        return Ok(Served { release_date: cross_ids.release_date, ..Served::new(entry, slot.key) });
    }
    let CacheSlot { key: cache_key, path: cache_path, suffix: lb_cache_suffix } = slot;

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
    // Finished moments ago for another request: no render to wait for.
    let is_done = state.image_inflight.contains_key(&cache_key);
    let image: ImageData = state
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
                None if kind == cache::ImageType::Logo => {
                    try_logo_fallback(&ctx.state, &ctx.resolved, fanart_lang, fanart_is_primary, &ctx.failure_key, image_size)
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
            let image = post_render_cache(&ctx.state, bytes, &ctx.cache_path, &ctx.cache_key, release_date.as_deref(), image_type, ctx.cross_ids, id_type, ctx.lb_cache_suffix.to_string()).await;
            Ok::<_, AppError>(image)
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

    Ok(Served { rendered: !is_done, ..insert_rendered(state, cache_key, image, cross_ids.release_date.as_deref()).await })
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
    fn compute_cdn_max_age_old_film() {
        for date in ["2000-01-01", "1970-01-01", "1969-12-31", "1902-09-01"] {
            assert_eq!(compute_cdn_max_age(Some(date), 86400, 31_536_000), 365 * 24 * 3600, "{date}");
        }
    }

    #[test]
    fn compute_cdn_max_age_unknown_or_future_date() {
        let invalid = ["not-a-date", "", "1969-02-30", "0000-00-00", "0001-01-01"].map(Some);
        for date in invalid.into_iter().chain([None, Some("2099-01-01")]) {
            assert_eq!(compute_cdn_max_age(date, 86400, 31_536_000), 86400, "{date:?}");
        }
    }

    #[test]
    fn compute_cdn_max_age_recent_film() {
        // A CDN copy can't be refreshed early, so it must expire well before the
        // film is twice as old.
        for days in [30, 200, 360] {
            let date = (chrono::Utc::now() - chrono::Duration::days(days)).format("%Y-%m-%d").to_string();
            let max_age = compute_cdn_max_age(Some(&date), 86400, 31_536_000);
            // One day more, as the film's age includes the current time of day.
            let limit = 86400 + (days as u64 + 1) * 86400 / 4;
            assert!((86400..=limit).contains(&max_age), "{days} days: {max_age} > {limit}");
        }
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
            media_type: MediaType::Tv,
            poster_path: None,
            release_date: Some("2020-01-01".into()),
            episode: None,
        };
        let ratings = ratings::RatingsResult {
            badges: vec![],
            tmdb_id: Some(100),
            tvdb_id: Some(999),
            imdb_id: Some("tt1234567".into()),
            incomplete: false,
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
        };
        let ratings = ratings::RatingsResult {
            badges: vec![],
            tmdb_id: Some(200),
            tvdb_id: Some(999),
            imdb_id: Some("tt2222222".into()),
            incomplete: false,
        };
        let info = CrossIdInfo::from_resolved(&resolved, &ratings);
        // Resolved values take precedence over ratings
        assert_eq!(info.imdb_id.as_deref(), Some("tt1111111"));
        assert_eq!(info.tvdb_id, Some(500));
    }

    #[test]
    fn only_one_concurrent_caller_takes_a_lock() {
        const KEYS: usize = 20_000;
        let locks = moka::sync::Cache::new(2 * KEYS as u64);
        let keys: Vec<String> = (0..KEYS).map(|n| n.to_string()).collect();
        // Racing through the same keys, the threads keep meeting at one of them.
        let taken: usize = std::thread::scope(|scope| {
            let threads: Vec<_> =
                (0..4).map(|_| scope.spawn(|| keys.iter().filter(|key| take_lock(&locks, key)).count())).collect();
            threads.into_iter().map(|t| t.join().unwrap()).sum()
        });
        assert_eq!(taken, KEYS);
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
            for kind in [cache::ImageType::Poster, cache::ImageType::Logo, cache::ImageType::Backdrop, cache::ImageType::Episode] {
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
        // Regression: `trakt` is beyond the default limit (3) for a title with all
        // sources, so `ratings_order_suffixes` gives the same without it — but the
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

    /// Two settings must share an address if, and only if, they give the same badges for
    /// every title. A title can have any of the sources, so all combinations count.
    #[test]
    fn settings_hash_is_shared_by_exactly_the_orders_with_the_same_badges() {
        use std::collections::{hash_map::Entry, HashMap};
        const DEFAULT_WITH_TAIL_SWAPPED: &str = "mal,imdb,lb,rt,mc,rta,tmdb,trakt,ebert,mdblist";
        let default_order = crate::services::db::default_ratings_order();
        assert_ne!(default_order, DEFAULT_WITH_TAIL_SWAPPED);
        let first_eight = default_order.split(',').take(8).collect::<Vec<_>>().join(",");
        let orders = [
            "",
            &default_order,
            &first_eight,
            DEFAULT_WITH_TAIL_SWAPPED,
            // As in `CANONICAL_ORDER` and `BADGE_ORDER`.
            "mal,imdb,lb,rt,rta,mc,tmdb,trakt,mdblist,ebert",
            "imdb,tmdb,rt,rta,mc,trakt,lb,mal,mdblist,ebert",
            "imdb",
            "imdb,rt",
            "imdb, rt",
            "imdb,tmdb",
            "mal,imdb,lb",
            "mal,imdb,rt,lb",
            "mal,imdb,lb,rt,mc",
            "trakt",
            "trakt,mal,imdb,lb,rt,mc,rta,tmdb,mdblist,ebert",
            "ebert,mdblist,trakt,tmdb,mc,rta,rt,lb,imdb,mal",
        ];
        let excludes = ["", "trakt", "mal", "imdb,rt", "rt,imdb", "mal,imdb,lb,rt,rta,mc,tmdb,trakt,mdblist"];

        let chars: Vec<char> =
            ratings::RatingSource::all_keys().into_iter().filter_map(ratings::RatingSource::from_key).map(|s| s.cache_char()).collect();
        let titles: Vec<String> = (0..1usize << chars.len())
            .map(|set| chars.iter().enumerate().filter(|(i, _)| set & (1 << i) != 0).map(|(_, c)| c).collect())
            .collect();

        let mut by_badges = HashMap::new();
        let mut by_hash = HashMap::new();
        for exclude in excludes {
            for order in orders {
                for limit in 0..=10 {
                    let name = format!("order {order:?}, exclude {exclude:?}, limit {limit}");
                    let mut badges: String =
                        titles.iter().map(|title| ratings::badges_suffix_from_available(title, order, exclude, limit)).collect();
                    if limit == 0 {
                        // No badges, whatever is excluded. The addresses differ all the same.
                        badges.push_str(&ratings::exclude_cache_token(exclude));
                    }
                    let settings = RenderSettings {
                        ratings_order: order.into(),
                        ratings_exclude: exclude.into(),
                        ratings_limit: limit,
                        ..RenderSettings::default()
                    };
                    let hash = settings_hash(&settings, cache::ImageType::Poster, None);
                    match by_hash.entry(hash.clone()) {
                        Entry::Vacant(entry) => {
                            entry.insert((badges.clone(), name.clone()));
                        }
                        Entry::Occupied(entry) => {
                            let (other_badges, other) = entry.get();
                            assert!(*other_badges == badges, "one address for different badges:\n  {other}\n  {name}");
                        }
                    }
                    match by_badges.entry(badges) {
                        Entry::Vacant(entry) => {
                            entry.insert((hash, name));
                        }
                        Entry::Occupied(entry) => {
                            let (other_hash, other) = entry.get();
                            assert!(*other_hash == hash, "two addresses for the same badges:\n  {other}\n  {name}");
                        }
                    }
                }
            }
        }
    }

    /// CDNs and visitors hold these addresses. If they change, the CDN has to fetch
    /// every image again.
    #[test]
    fn settings_hash_of_common_settings_is_unchanged() {
        use cache::ImageType::*;
        let default = RenderSettings::default();
        let trakt_first =
            RenderSettings { ratings_order: "trakt,mal,imdb,lb,rt,mc,rta,tmdb,mdblist,ebert".into(), ..default.clone() };
        let without_trakt = RenderSettings { ratings_exclude: "trakt".into(), ..default.clone() };
        let no_ratings = RenderSettings { ratings_order: "imdb".into(), ratings_limit: 0, ..default.clone() };
        for (name, settings, kind, hash) in [
            ("default", &default, Poster, "8bdb1768dd1b3132ada6de21029b5409"),
            ("default", &default, Logo, "06eee1d8006a741dce617b28d47a2da7"),
            ("default", &default, Backdrop, "39a94317905cff6333c8bb45d82341c2"),
            ("default", &default, Episode, "83a581493691d1455e5d4d98c12dfef8"),
            ("trakt first", &trakt_first, Poster, "45d54fa1c015829e0226e8ae5ff31604"),
            ("trakt first", &trakt_first, Logo, "a5f8901b81a5c32349642919a428a2ed"),
            ("without trakt", &without_trakt, Poster, "2cec52a7b3ebd3650d18691c292008e7"),
            ("no ratings", &no_ratings, Poster, "cecd7d5a5649daadbb24810cc6ab9ce7"),
        ] {
            assert_eq!(settings_hash(settings, kind, None), hash, "{name}, {kind:?}");
        }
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
            media_type: MediaType::Tv,
            poster_path: None,
            release_date: None,
            episode: None,
        };
        let ratings = ratings::RatingsResult {
            badges: vec![],
            tmdb_id: None,
            tvdb_id: Some(777),
            imdb_id: Some("tt9999999".into()),
            incomplete: false,
        };
        let info = CrossIdInfo::from_resolved(&resolved, &ratings);
        // Both backfilled from ratings
        assert_eq!(info.imdb_id.as_deref(), Some("tt9999999"));
        assert_eq!(info.tvdb_id, Some(777));
    }

    #[test]
    fn cross_id_info_backfills_tvdb_from_ratings_except_for_movies() {
        let info = |media_type, tvdb_id| {
            let resolved = id::ResolvedId {
                imdb_id: Some("tt0133093".into()),
                tmdb_id: 603,
                tvdb_id,
                media_type,
                poster_path: None,
                release_date: None,
                episode: None,
            };
            let ratings = ratings::RatingsResult { tvdb_id: Some(169), ..Default::default() };
            CrossIdInfo::from_resolved(&resolved, &ratings)
        };
        assert_eq!(info(MediaType::Movie, None).tvdb_id, None);
        assert_eq!(info(MediaType::Tv, None).tvdb_id, Some(169));
        // An id the movie was resolved with is kept.
        assert_eq!(info(MediaType::Movie, Some(500)).tvdb_id, Some(500));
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
