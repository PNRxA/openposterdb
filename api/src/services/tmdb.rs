use std::sync::Arc;

use crate::error::AppError;
use crate::services::image_download::{self, Downloaded, ImageDownloadLimits};
use crate::services::retry::{self, TMDB_API_RETRY, TMDB_CDN_RETRY};
use serde::de::DeserializeOwned;
use zeroize::Zeroizing;

use super::lang::{lang_base, lang_region};

/// Standard movie-poster aspect ratio (width:height = 2:3 ≈ 0.667).
const POSTER_TARGET_RATIO: f64 = 2.0 / 3.0;
/// Tolerance around [`POSTER_TARGET_RATIO`] for treating a poster as "standard".
/// TMDB posters are 0.667 (2:3) or occasionally 0.675; this admits both while
/// rejecting square (1.0) or otherwise off-ratio art.
const POSTER_RATIO_TOL: f64 = 0.05;

#[derive(Clone)]
pub struct TmdbClient {
    api_key: Arc<Zeroizing<String>>,
    http: reqwest::Client,
    /// Timeouts / concurrency for image CDN downloads (separate from API calls).
    images: ImageDownloadLimits,
    /// API root; only overridden in tests to point at a mock server.
    api_base: Arc<str>,
    /// Image CDN root; only overridden in tests to point at a mock server.
    image_base: Arc<str>,
}

const TMDB_API_BASE: &str = "https://api.themoviedb.org/3";
const TMDB_IMAGE_BASE: &str = "https://image.tmdb.org/t/p";

impl TmdbClient {
    pub fn new(api_key: String, http: reqwest::Client) -> Self {
        Self {
            api_key: Arc::new(Zeroizing::new(api_key)),
            http,
            images: ImageDownloadLimits::default(),
            api_base: TMDB_API_BASE.into(),
            image_base: TMDB_IMAGE_BASE.into(),
        }
    }

    /// Point API calls (not image CDN downloads) at a different root, e.g. a
    /// local mock server.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_api_base(mut self, api_base: &str) -> Self {
        self.api_base = api_base.into();
        self
    }

    /// Point image CDN downloads at a different root, e.g. a local mock server.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_image_base(mut self, image_base: &str) -> Self {
        self.image_base = image_base.into();
        self
    }

    /// Override the image-download limits (timeouts, concurrency).
    pub fn with_image_limits(mut self, images: ImageDownloadLimits) -> Self {
        self.images = images;
        self
    }

    pub async fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        params: &[(&str, &str)],
    ) -> Result<T, AppError> {
        let url = format!("{}{path}", self.api_base);
        let resp = retry::send_with_retry(&TMDB_API_RETRY, || {
            let mut req = self.http.get(&url).query(&[("api_key", self.api_key.as_str())]);
            if !params.is_empty() {
                req = req.query(params);
            }
            req.send()
        })
        .await?;
        // TMDB answers 404 for an id it doesn't have (e.g. `/tv/{id}` for a
        // nonexistent or deleted series). That's a client-facing "not found",
        // not an upstream failure, so it must not surface as a 500 (issue #86).
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            let resource = path.split('?').next().unwrap_or(path);
            return Err(AppError::IdNotFound(format!("{resource} (not found on TMDB)")));
        }
        let resp = resp.error_for_status()?;
        Ok(resp.json().await?)
    }

    /// Build the CDN URL for an image `file_path` at the given size.
    ///
    /// TMDB lists some logos as `.svg`, which we can't decode. The CDN serves a
    /// rasterised rendition (scaled to `size`, transparency kept) when the same
    /// path is requested as `.png`, so ask for that instead (issue #90).
    fn image_url(&self, file_path: &str, size: &str) -> String {
        let base = &self.image_base;
        match file_path.rsplit_once('.') {
            Some((stem, ext)) if ext.eq_ignore_ascii_case("svg") => format!("{base}/{size}{stem}.png"),
            _ => format!("{base}/{size}{file_path}"),
        }
    }

    pub async fn fetch_poster_bytes(&self, poster_path: &str, tmdb_size: &str) -> Result<Vec<u8>, AppError> {
        self.fetch_image_bytes(poster_path, tmdb_size).await
    }

    /// Fetch poster bytes with If-Modified-Since. Returns `None` on 304 Not Modified.
    pub async fn fetch_poster_bytes_conditional(
        &self,
        poster_path: &str,
        tmdb_size: &str,
        if_modified_since: Option<std::time::SystemTime>,
    ) -> Result<Option<Vec<u8>>, AppError> {
        let url = self.image_url(poster_path, tmdb_size);
        let since_header = if_modified_since.map(|t| {
            let dt: chrono::DateTime<chrono::Utc> = t.into();
            dt.format("%a, %d %b %Y %H:%M:%S GMT").to_string()
        });
        let downloaded = image_download::download(&TMDB_CDN_RETRY, &self.images, || {
            let mut r = self.http.get(&url);
            if let Some(ref h) = since_header {
                r = r.header(reqwest::header::IF_MODIFIED_SINCE, h.as_str());
            }
            r
        })
        .await?;
        match downloaded {
            Downloaded::Body(bytes) => Ok(Some(bytes)),
            Downloaded::NotModified => Ok(None),
        }
    }

    /// Fetch a title's images in `lang` plus language-less ones, or in every
    /// language when `lang` is `None`.
    pub async fn get_images(&self, media_type: &str, tmdb_id: u64, lang: Option<&str>) -> Result<TmdbImagesResponse, AppError> {
        let path = format!("/{media_type}/{tmdb_id}/images");
        let Some(lang) = lang else {
            // Without `include_image_language` TMDB returns all languages.
            return self.get(&path, &[]).await;
        };
        let base = lang_base(lang);
        let include_lang = if base.is_empty() {
            "null".to_string()
        } else {
            format!("{base},null")
        };
        self.get(&path, &[("include_image_language", &include_lang)]).await
    }

    /// The title's original language (ISO 639-1), if TMDB lists one.
    pub async fn get_original_language(&self, media_type: &str, tmdb_id: u64) -> Result<Option<String>, AppError> {
        #[derive(serde::Deserialize)]
        struct Details {
            original_language: Option<String>,
        }
        let details: Details = self.get(&format!("/{media_type}/{tmdb_id}"), &[]).await?;
        Ok(details.original_language)
    }

    /// Select the best image regardless of language, preferring
    /// `original_language`. Ties keep TMDB's own order.
    pub fn select_any_language<'a>(images: &'a [TmdbImage], original_language: Option<&str>) -> Option<&'a TmdbImage> {
        let is_original = |img: &TmdbImage| original_language.is_some() && img.iso_639_1.as_deref() == original_language;
        // `max_by` returns the last of equal elements, so iterate in reverse.
        images.iter().rev().max_by(|a, b| {
            is_original(a).cmp(&is_original(b)).then(a.vote_average.total_cmp(&b.vote_average))
        })
    }

    /// Select the best image from a list of TMDB images.
    ///
    /// When `textless` is true, only null-language images (no text overlay) are
    /// considered — returns `None` if none exist so the caller can fall back to
    /// another source (e.g. fanart.tv).
    ///
    /// When `textless` is false and `lang` is non-empty: try requested lang,
    /// then English fallback. Returns `None` if neither matches so the caller
    /// uses the default image (e.g. `resolved.poster_path`) rather than
    /// silently returning a textless image.
    ///
    /// When `lang` is empty (e.g. backdrops): returns the best null-language
    /// image, since backdrops are inherently language-agnostic.
    pub fn select_image<'a>(images: &'a [TmdbImage], lang: &str, textless: bool) -> Option<&'a TmdbImage> {
        Self::select_image_ranked(images, lang, textless, None)
    }

    /// Like [`select_image`], but for posters: among the candidates in each
    /// language tier, prefer art close to the standard 2:3 aspect ratio before
    /// falling back to highest vote. This keeps non-2:3 source posters (which
    /// downstream apps crop, cutting off title art — issue #15) from being
    /// chosen when a 2:3 poster is available. Falls back to vote-only ranking
    /// when no candidate is near 2:3.
    pub fn select_poster<'a>(images: &'a [TmdbImage], lang: &str, textless: bool) -> Option<&'a TmdbImage> {
        Self::select_image_ranked(images, lang, textless, Some(POSTER_TARGET_RATIO))
    }

    fn select_image_ranked<'a>(
        images: &'a [TmdbImage],
        lang: &str,
        textless: bool,
        target_ratio: Option<f64>,
    ) -> Option<&'a TmdbImage> {
        // Rank candidates by (near-target aspect ratio, then vote_average).
        // `max_by` picks a standard-ratio image over any off-ratio one, and the
        // highest vote among equals. With `target_ratio = None` (logos,
        // backdrops) the ratio key is always false, so ranking is vote-only —
        // identical to the previous behavior.
        let rank = |img: &TmdbImage| -> (bool, f64) {
            let standard = match target_ratio {
                Some(r) => img.aspect_ratio > 0.0 && (img.aspect_ratio - r).abs() <= POSTER_RATIO_TOL,
                None => false,
            };
            (standard, img.vote_average)
        };
        let cmp = |a: &&TmdbImage, b: &&TmdbImage| {
            rank(a).partial_cmp(&rank(b)).unwrap_or(std::cmp::Ordering::Equal)
        };
        let find_best = |target: Option<&str>| -> Option<&TmdbImage> {
            images
                .iter()
                .filter(|img| img.iso_639_1.as_deref() == target)
                .max_by(cmp)
        };

        if textless {
            return find_best(None);
        }
        // Language-agnostic request (e.g. backdrops) — return best null-language image
        if lang.is_empty() {
            return find_best(None);
        }

        let base = lang_base(lang);
        let region = lang_region(lang);

        // 1. Exact regional match (e.g. iso_639_1="pt" AND iso_3166_1="BR" for lang="pt-BR")
        if let Some(region) = region {
            let regional = images
                .iter()
                .filter(|img| img.iso_639_1.as_deref() == Some(base) && img.iso_3166_1.as_deref() == Some(region))
                .max_by(cmp);
            if let Some(img) = regional {
                return Some(img);
            }
        }
        // 2. Base language match (any region)
        if let Some(img) = find_best(Some(base)) {
            return Some(img);
        }
        // 3. English fallback
        if base != "en" {
            if let Some(img) = find_best(Some("en")) {
                return Some(img);
            }
        }
        // No match — return None so caller uses the default image
        None
    }

    /// Fetch image bytes from the TMDB CDN for any image type (poster, logo, backdrop).
    pub async fn fetch_image_bytes(&self, file_path: &str, size: &str) -> Result<Vec<u8>, AppError> {
        let url = self.image_url(file_path, size);
        match image_download::download(&TMDB_CDN_RETRY, &self.images, || self.http.get(&url)).await? {
            Downloaded::Body(bytes) => Ok(bytes),
            // Unconditional GET — a 304 here would be an upstream bug.
            Downloaded::NotModified => Err(AppError::Other("tmdb-cdn returned 304 to an unconditional request".into())),
        }
    }
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct TmdbImage {
    pub file_path: String,
    pub iso_639_1: Option<String>,
    #[serde(default)]
    pub iso_3166_1: Option<String>,
    pub vote_average: f64,
    /// Source aspect ratio (width/height) as reported by TMDB. Defaults to 0.0
    /// when absent, which the poster selector treats as "unknown" (never
    /// preferred as a standard-ratio candidate).
    #[serde(default)]
    pub aspect_ratio: f64,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct TmdbImagesResponse {
    #[serde(default)]
    pub backdrops: Vec<TmdbImage>,
    #[serde(default)]
    pub logos: Vec<TmdbImage>,
    #[serde(default)]
    pub posters: Vec<TmdbImage>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn img(path: &str, lang: Option<&str>, vote: f64) -> TmdbImage {
        // Default to a standard 2:3 ratio; the language-selection tests use
        // `select_image` (no ratio preference), so this value is irrelevant there.
        img_ar(path, lang, vote, 2.0 / 3.0)
    }

    fn img_ar(path: &str, lang: Option<&str>, vote: f64, aspect_ratio: f64) -> TmdbImage {
        TmdbImage {
            file_path: path.to_string(),
            iso_639_1: lang.map(|s| s.to_string()),
            iso_3166_1: None,
            vote_average: vote,
            aspect_ratio,
        }
    }

    fn img_regional(path: &str, lang: &str, region: &str, vote: f64) -> TmdbImage {
        TmdbImage {
            file_path: path.to_string(),
            iso_639_1: Some(lang.to_string()),
            iso_3166_1: Some(region.to_string()),
            vote_average: vote,
            aspect_ratio: 2.0 / 3.0,
        }
    }

    #[test]
    fn image_url_requests_png_rendition_of_svg() {
        let tmdb = TmdbClient::new("test".into(), reqwest::Client::new());
        assert_eq!(tmdb.image_url("/logo.svg", "w780"), "https://image.tmdb.org/t/p/w780/logo.png");
        assert_eq!(tmdb.image_url("/logo.SVG", "original"), "https://image.tmdb.org/t/p/original/logo.png");
    }

    #[test]
    fn image_url_leaves_raster_paths_unchanged() {
        let tmdb = TmdbClient::new("test".into(), reqwest::Client::new());
        for path in ["/a.jpg", "/a.png", "/a.webp", "/svg.jpg", "/a.svg.png", "/svg"] {
            assert_eq!(tmdb.image_url(path, "w780"), format!("https://image.tmdb.org/t/p/w780{path}"));
        }
    }

    #[test]
    fn select_image_empty_list() {
        assert!(TmdbClient::select_image(&[], "en", false).is_none());
        assert!(TmdbClient::select_image(&[], "en", true).is_none());
    }

    #[test]
    fn select_image_exact_lang_match() {
        let images = vec![
            img("/en.jpg", Some("en"), 7.0),
            img("/de.jpg", Some("de"), 8.0),
        ];
        let selected = TmdbClient::select_image(&images, "de", false).unwrap();
        assert_eq!(selected.file_path, "/de.jpg");
    }

    #[test]
    fn select_image_falls_back_to_english() {
        let images = vec![
            img("/en.jpg", Some("en"), 6.0),
            img("/null.jpg", None, 9.0),
        ];
        // Requesting French, no French available → should fall back to English
        let selected = TmdbClient::select_image(&images, "fr", false).unwrap();
        assert_eq!(selected.file_path, "/en.jpg");
    }

    #[test]
    fn select_image_no_match_returns_none() {
        // Only textless (null-lang) images — should NOT be returned when textless=false
        let images = vec![
            img("/null.jpg", None, 9.0),
        ];
        assert!(TmdbClient::select_image(&images, "de", false).is_none());
    }

    #[test]
    fn select_image_english_request_no_english_returns_none() {
        // Requesting English, only null-lang available
        let images = vec![
            img("/null.jpg", None, 9.0),
        ];
        assert!(TmdbClient::select_image(&images, "en", false).is_none());
    }

    #[test]
    fn select_image_textless_returns_null_lang() {
        let images = vec![
            img("/en.jpg", Some("en"), 9.0),
            img("/null.jpg", None, 5.0),
        ];
        let selected = TmdbClient::select_image(&images, "en", true).unwrap();
        assert_eq!(selected.file_path, "/null.jpg");
    }

    #[test]
    fn select_image_textless_no_null_lang() {
        let images = vec![
            img("/en.jpg", Some("en"), 9.0),
        ];
        assert!(TmdbClient::select_image(&images, "en", true).is_none());
    }

    #[test]
    fn select_image_picks_highest_vote() {
        let images = vec![
            img("/en_low.jpg", Some("en"), 3.0),
            img("/en_high.jpg", Some("en"), 8.0),
            img("/en_mid.jpg", Some("en"), 5.0),
        ];
        let selected = TmdbClient::select_image(&images, "en", false).unwrap();
        assert_eq!(selected.file_path, "/en_high.jpg");
    }

    #[test]
    fn select_image_empty_lang_returns_null_lang() {
        // Backdrops use empty lang — should return null-language images
        let images = vec![
            img("/en.jpg", Some("en"), 9.0),
            img("/null.jpg", None, 5.0),
        ];
        let selected = TmdbClient::select_image(&images, "", false).unwrap();
        assert_eq!(selected.file_path, "/null.jpg");
    }

    #[test]
    fn select_image_empty_lang_no_null_returns_none() {
        let images = vec![
            img("/en.jpg", Some("en"), 9.0),
        ];
        assert!(TmdbClient::select_image(&images, "", false).is_none());
    }

    #[test]
    fn select_image_regional_exact_match() {
        let images = vec![
            img_regional("/pt_br.jpg", "pt", "BR", 5.0),
            img_regional("/pt_pt.jpg", "pt", "PT", 7.0),
        ];
        let selected = TmdbClient::select_image(&images, "pt-BR", false).unwrap();
        assert_eq!(selected.file_path, "/pt_br.jpg");
    }

    #[test]
    fn select_image_regional_falls_back_to_base_lang() {
        // No BR-specific image, but a PT one exists — should match via base "pt"
        let images = vec![
            img_regional("/pt_pt.jpg", "pt", "PT", 7.0),
        ];
        let selected = TmdbClient::select_image(&images, "pt-BR", false).unwrap();
        assert_eq!(selected.file_path, "/pt_pt.jpg");
    }

    #[test]
    fn select_image_regional_falls_back_to_english() {
        // No Portuguese images at all — should fall back to English
        let images = vec![
            img("/en.jpg", Some("en"), 6.0),
        ];
        let selected = TmdbClient::select_image(&images, "pt-BR", false).unwrap();
        assert_eq!(selected.file_path, "/en.jpg");
    }

    #[test]
    fn select_image_base_lang_gets_both_regions() {
        // Requesting "pt" (no region) — should pick highest-voted regardless of region
        let images = vec![
            img_regional("/pt_br.jpg", "pt", "BR", 5.0),
            img_regional("/pt_pt.jpg", "pt", "PT", 7.0),
        ];
        let selected = TmdbClient::select_image(&images, "pt", false).unwrap();
        assert_eq!(selected.file_path, "/pt_pt.jpg");
    }

    #[test]
    fn select_image_english_regional_skips_redundant_fallback() {
        // Requesting "en-US" — should match iso_639_1="en" directly, not attempt English fallback
        let images = vec![
            img("/en.jpg", Some("en"), 7.0),
            img("/de.jpg", Some("de"), 9.0),
        ];
        let selected = TmdbClient::select_image(&images, "en-US", false).unwrap();
        assert_eq!(selected.file_path, "/en.jpg");
    }

    #[test]
    fn select_image_english_regional_exact_match() {
        // Requesting "en-GB" — should prefer iso_3166_1="GB" over generic English
        let images = vec![
            img("/en.jpg", Some("en"), 9.0),
            img_regional("/en_gb.jpg", "en", "GB", 5.0),
        ];
        let selected = TmdbClient::select_image(&images, "en-GB", false).unwrap();
        assert_eq!(selected.file_path, "/en_gb.jpg");
    }

    #[test]
    fn select_any_language_prefers_original_then_vote_then_order() {
        let images = vec![
            img("/zh.png", Some("zh"), 5.0),
            img("/tr_low.png", Some("tr"), 1.0),
            img("/tr_high.png", Some("tr"), 3.0),
            img("/ar.png", Some("ar"), 5.0),
        ];
        let pick = |orig| TmdbClient::select_any_language(&images, orig).unwrap().file_path.as_str();
        assert_eq!(pick(Some("tr")), "/tr_high.png");
        // Original language has no logo, or is unknown: top vote, first listed on a tie.
        assert_eq!(pick(Some("ja")), "/zh.png");
        assert_eq!(pick(None), "/zh.png");
        assert!(TmdbClient::select_any_language(&[], Some("tr")).is_none());
    }

    #[test]
    fn select_poster_prefers_standard_ratio_over_higher_vote() {
        // A square poster with a higher vote should lose to a true 2:3 poster.
        let images = vec![
            img_ar("/square.jpg", Some("en"), 9.0, 1.0),
            img_ar("/poster.jpg", Some("en"), 6.0, 2.0 / 3.0),
        ];
        let selected = TmdbClient::select_poster(&images, "en", false).unwrap();
        assert_eq!(selected.file_path, "/poster.jpg");
    }

    #[test]
    fn select_poster_prefers_highest_vote_among_standard_ratio() {
        let images = vec![
            img_ar("/p_low.jpg", Some("en"), 5.0, 2.0 / 3.0),
            img_ar("/p_high.jpg", Some("en"), 8.0, 0.675), // within tolerance of 2:3
            img_ar("/square.jpg", Some("en"), 9.5, 1.0),
        ];
        let selected = TmdbClient::select_poster(&images, "en", false).unwrap();
        assert_eq!(selected.file_path, "/p_high.jpg");
    }

    #[test]
    fn select_poster_falls_back_to_vote_when_no_standard_ratio() {
        let images = vec![
            img_ar("/square_low.jpg", Some("en"), 3.0, 1.0),
            img_ar("/square_high.jpg", Some("en"), 8.0, 1.0),
        ];
        let selected = TmdbClient::select_poster(&images, "en", false).unwrap();
        assert_eq!(selected.file_path, "/square_high.jpg");
    }

    #[test]
    fn select_image_ignores_aspect_ratio() {
        // The generic selector (logos/backdrops) stays vote-only regardless of ratio.
        let images = vec![
            img_ar("/wide_high.jpg", Some("en"), 9.0, 1.78),
            img_ar("/poster_low.jpg", Some("en"), 4.0, 2.0 / 3.0),
        ];
        let selected = TmdbClient::select_image(&images, "en", false).unwrap();
        assert_eq!(selected.file_path, "/wide_high.jpg");
    }
}
