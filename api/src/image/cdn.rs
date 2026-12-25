//! Content-addressed `/c/` addresses: building them, finding the settings behind a
//! hash, and recording which address an image was served under. The record keeps
//! addresses working after a restart, and lets the admin pages show an image that
//! only the CDN still has.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use crate::cache::ImageType;
use crate::entity::{cdn_settings, image_meta};
use crate::error::AppError;
use crate::image::serve::{self, Served};
use crate::services::db::{self, ImageSize, RenderSettings};
use crate::AppState;

/// URL path segment of each image type.
pub(crate) fn route_segment(kind: ImageType) -> &'static str {
    match kind {
        ImageType::Poster => "poster-default",
        ImageType::Logo => "logo-default",
        ImageType::Backdrop => "backdrop-default",
        ImageType::Episode => "episode-default",
    }
}

/// What follows the bare title id in an address: the file extension and image size
/// as they were requested. The hash is the same with and without them, but to the
/// CDN they are different addresses.
pub fn address_tail(kind: ImageType, id_value_raw: &str, image_size: Option<ImageSize>) -> String {
    let mut tail = id_value_raw[kind.strip_ext(id_value_raw).len()..].to_string();
    if let Some(size) = image_size {
        tail.push_str("?imageSize=");
        tail.push_str(size.query_str());
    }
    tail
}

/// The `/c/` address of an image. Redirects and the admin pages both use this, so
/// that the admin pages ask the CDN for the very address visitors use.
pub fn address(hash: &str, id_type: &str, kind: ImageType, title_id: &str, tail: &str) -> String {
    format!("/c/{hash}/{id_type}/{}/{title_id}{tail}", route_segment(kind))
}

/// The settings behind a hash: from memory, else as recorded in the database, which
/// is then read once per hash while it stays in memory. `None` for an unknown hash.
pub async fn find_settings(state: &AppState, hash: &str) -> Result<Option<Arc<RenderSettings>>, Arc<AppError>> {
    if let Some(settings) = state.settings_hash_registry.get(hash).await {
        return Ok(Some(settings));
    }
    // Anything else can't have come from us, so spare the database.
    if hash.len() != 32 || !hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Ok(None);
    }
    // An unknown hash is an "error" to moka, so that it isn't remembered: a redirect
    // can make it known at any moment.
    state
        .settings_hash_registry
        .try_get_with(hash.to_string(), async {
            match db::find_cdn_settings_by_hash(&state.db, hash).await {
                Ok(Some(settings)) => Ok(Arc::new(settings)),
                Ok(None) => Err(None),
                Err(e) => Err(Some(Arc::new(e))),
            }
        })
        .await
        .map(Some)
        .or_else(|e| match &*e {
            None => Ok(None),
            Some(e) => Err(e.clone()),
        })
}

/// Remember the address an image was just served under, in the background. Costs a
/// memory lookup when there is nothing new.
pub async fn record_address(
    state: &AppState,
    hash: &str,
    tail: String,
    settings: Arc<RenderSettings>,
    kind: ImageType,
    image_size: Option<ImageSize>,
    served: Served,
) {
    let Some(cache_key) = served.cache_key else { return };
    let address_known = served.address_known;
    let address_key = format!("{hash}{tail}");
    if address_known.load(Ordering::Relaxed) && state.cdn_settings_ids.get(&address_key).await.is_some() {
        return;
    }
    // Anyone can put a hash together with another kind or size. That serves an image
    // too, but no redirect leads there. Nor to a hash from before an upgrade that
    // changed how it is computed.
    if serve::settings_hash(&settings, kind, image_size) != hash {
        return;
    }
    let hash = hash.to_string();
    let state2 = state.clone();
    serve::spawn_locked(state, format!("cdn/{cache_key}/{address_key}"), async move {
        // Set here rather than before: a request that finds the lock taken must not
        // use up the flag.
        let is_new = !address_known.swap(true, Ordering::Relaxed);
        let result = async {
            let id = match state2.cdn_settings_ids.get(&address_key).await {
                Some(id) => id,
                None => {
                    let id = db::upsert_cdn_settings(&state2.db, &hash, &tail, &settings).await?;
                    state2.cdn_settings_ids.insert(address_key, id).await;
                    id
                }
            };
            if is_new {
                db::set_image_cdn_settings(&state2.db, &cache_key, kind, id).await?;
            }
            Ok::<_, AppError>(())
        }
        .await;
        if let Err(e) = result {
            tracing::warn!(error = %e, key = %cache_key, "failed to record CDN address");
        }
    });
}

/// Remove stored settings that nothing needs any more, if it is time to.
pub async fn clean_up_settings(state: &AppState, cleanup: &mut db::CdnSettingsCleanup) {
    let result = cleanup.run_if_due(&state.db).await;
    // Also after a failure, which can come after some were deleted.
    if !matches!(result, Ok(0)) {
        state.cdn_settings_ids.invalidate_all();
    }
    match result {
        Ok(0) => {}
        Ok(deleted) => tracing::info!(deleted, "removed unused CDN settings"),
        Err(e) => tracing::warn!(error = %e, "failed to remove unused CDN settings"),
    }
}

/// The recorded address of an image, or `None` if there is none that shows it.
pub async fn recorded_address(
    state: &AppState,
    kind: ImageType,
    row: &image_meta::Model,
) -> Result<Option<String>, AppError> {
    let Some(id) = row.cdn_settings_id else { return Ok(None) };
    let Some(cdn_settings::Model { hash, tail, settings, .. }) = db::find_cdn_settings(&state.db, id).await? else {
        return Ok(None);
    };
    let Some((id_type, cache_value)) = row.cache_key.split_once('/') else { return Ok(None) };
    // The origin can't serve an address whose settings it can't read.
    if db::parse_cdn_settings(&settings).is_none() {
        return Ok(None);
    }
    // The address stays the same when the title's ratings or artwork change, but the
    // cache key doesn't.
    if db::is_address_reused(&state.db, row).await? {
        return Ok(None);
    }
    Ok(Some(address(&hash, id_type, kind, crate::cache::title_id(cache_value), &tail)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tail_is_whatever_follows_the_title_id() {
        use ImageType::*;
        assert_eq!(address_tail(Poster, "tt1", None), "");
        assert_eq!(address_tail(Poster, "tt1.jpg", None), ".jpg");
        assert_eq!(address_tail(Logo, "tt1.png", Some(ImageSize::VeryLarge)), ".png?imageSize=very-large");
        assert_eq!(address_tail(Backdrop, "tt1", Some(ImageSize::Small)), "?imageSize=small");
        // Not this kind's extension, so it is taken as part of the id.
        assert_eq!(address_tail(Logo, "tt1.jpg", None), "");
    }

    #[test]
    fn address_has_the_route_of_its_kind() {
        assert_eq!(address("ab", "imdb", ImageType::Logo, "tt1", ".png"), "/c/ab/imdb/logo-default/tt1.png");
        assert_eq!(address("ab", "tmdb", ImageType::Episode, "episode-1-S1E1", ""), "/c/ab/tmdb/episode-default/episode-1-S1E1");
    }
}
