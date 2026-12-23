use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use sea_orm::*;
use tokio::fs;

use crate::entity::{available_ratings, image_meta};
use crate::error::AppError;
use crate::id::IdType;

pub struct CacheEntry {
    pub bytes: Vec<u8>,
    pub is_stale: bool,
}

#[derive(Clone)]
pub struct MemCacheEntry {
    pub bytes: bytes::Bytes,
    pub last_checked: Instant,
}

fn is_safe_path_component(s: &str) -> bool {
    !s.is_empty() && s != "." && s != ".." && !s.contains('/') && !s.contains('\\') && !s.contains('\0')
}

/// Reject id values that contain path traversal or null bytes.
/// Call this early — before any network calls — so malicious input
/// is caught as 400 rather than causing a downstream 500.
pub fn validate_id_value(id_value: &str) -> Result<(), AppError> {
    if !is_safe_path_component(id_value) {
        return Err(AppError::BadRequest("invalid id value".into()));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImageType {
    Poster,
    Logo,
    Backdrop,
    Episode,
}

impl ImageType {
    pub fn subdir(self) -> &'static str {
        match self {
            ImageType::Poster => "posters",
            ImageType::Logo => "logos",
            ImageType::Backdrop => "backdrops",
            ImageType::Episode => "episodes",
        }
    }

    pub fn ext(self) -> &'static str {
        match self {
            ImageType::Poster | ImageType::Backdrop | ImageType::Episode => "jpg",
            ImageType::Logo => "png",
        }
    }

    pub fn db_value(self) -> &'static str {
        match self {
            ImageType::Poster => "p",
            ImageType::Logo => "l",
            ImageType::Backdrop => "b",
            ImageType::Episode => "e",
        }
    }

    /// Cache key prefix for image kind (poster has none).
    pub fn kind_prefix(self) -> &'static str {
        match self {
            ImageType::Poster => "",
            ImageType::Logo => "_l",
            ImageType::Backdrop => "_b",
            ImageType::Episode => "_e",
        }
    }

    /// Strip the file extension matching this image type from a string.
    pub fn strip_ext(self, s: &str) -> &str {
        match self {
            ImageType::Poster | ImageType::Backdrop | ImageType::Episode => s.strip_suffix(".jpg").unwrap_or(s),
            ImageType::Logo => s.strip_suffix(".png").unwrap_or(s),
        }
    }

    /// Human-readable label.
    pub fn label(self) -> &'static str {
        match self {
            ImageType::Poster => "poster",
            ImageType::Logo => "logo",
            ImageType::Backdrop => "backdrop",
            ImageType::Episode => "episode",
        }
    }

    pub fn content_type(self) -> &'static str {
        match self {
            ImageType::Poster | ImageType::Backdrop | ImageType::Episode => "image/jpeg",
            ImageType::Logo => "image/png",
        }
    }

}

/// Path for a rendered (composited) image: `{cache_dir}/{subdir}/{id_type}/{id_value}.{ext}`
pub fn typed_cache_path(
    cache_dir: &str,
    image_type: ImageType,
    id_type: &str,
    id_value: &str,
) -> Result<PathBuf, AppError> {
    if !is_safe_path_component(id_value) {
        return Err(AppError::BadRequest("invalid id value".into()));
    }
    if !is_safe_path_component(id_type) {
        return Err(AppError::BadRequest("invalid id type".into()));
    }
    let ext = image_type.ext();
    Ok(Path::new(cache_dir)
        .join(image_type.subdir())
        .join(id_type)
        .join(format!("{id_value}.{ext}")))
}

/// Path for a TMDB base poster: `{cache_dir}/base/posters/{tmdb_size}/{filename}`
pub fn base_poster_path(cache_dir: &str, poster_path: &str, tmdb_size: &str) -> Result<PathBuf, AppError> {
    // poster_path is like "/abc123.jpg" from TMDB
    let filename = poster_path.trim_start_matches('/');
    if !is_safe_path_component(filename) {
        return Err(AppError::BadRequest("invalid poster path".into()));
    }
    if !is_safe_path_component(tmdb_size) {
        return Err(AppError::BadRequest("invalid tmdb size".into()));
    }
    Ok(Path::new(cache_dir).join("base").join("posters").join(tmdb_size).join(filename))
}

/// Path for a fanart base image: `{cache_dir}/base/fanart/{fanart_id}.{ext}`
pub fn base_fanart_path(cache_dir: &str, fanart_id: &str, ext: &str) -> Result<PathBuf, AppError> {
    if !is_safe_path_component(fanart_id) {
        return Err(AppError::BadRequest("invalid fanart id".into()));
    }
    if !is_safe_path_component(ext) {
        return Err(AppError::BadRequest("invalid file extension".into()));
    }
    Ok(Path::new(cache_dir).join("base").join("fanart").join(format!("{fanart_id}.{ext}")))
}

/// Path for a preview image: `{cache_dir}/preview/{subdir}/{suffix}.{ext}`
pub fn preview_path(cache_dir: &str, image_type: ImageType, suffix: &str, ext: &str) -> Result<PathBuf, AppError> {
    if !is_safe_path_component(suffix) {
        return Err(AppError::BadRequest("invalid preview suffix".into()));
    }
    if !is_safe_path_component(ext) {
        return Err(AppError::BadRequest("invalid file extension".into()));
    }
    Ok(Path::new(cache_dir).join("preview").join(image_type.subdir()).join(format!("{suffix}.{ext}")))
}

/// Read a cached file. `stale_secs = 0` means never stale.
pub async fn read(path: &Path, stale_secs: u64) -> Option<CacheEntry> {
    let bytes = fs::read(path).await.ok()?;
    let metadata = fs::metadata(path).await.ok()?;
    let modified = metadata.modified().ok()?;
    let age = SystemTime::now()
        .duration_since(modified)
        .unwrap_or_default()
        .as_secs();

    Some(CacheEntry {
        bytes,
        is_stale: stale_secs > 0 && age > stale_secs,
    })
}

pub async fn write(path: &Path, bytes: &[u8]) -> Result<(), AppError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).await?;
    }
    fs::write(path, bytes).await?;
    Ok(())
}

/// True if the rendered filename base `cache_value` (no extension) belongs to the
/// logical title identified by `id_value`.
///
/// Renders are named `{id_value}{variant}{suffix}`, where `variant` either is
/// empty or starts with `_` (e.g. `_t_de`, `_f_tl`, `_l`, `_b`) and `suffix`
/// always starts with `@` (the ratings token). The only characters that can
/// immediately follow `id_value` are therefore `_` or `@`, so we anchor on those
/// delimiters — a bare prefix match would let title `tt123` wrongly capture
/// `tt1234567`.
pub fn title_file_match(cache_value: &str, id_value: &str) -> bool {
    match cache_value.strip_prefix(id_value) {
        Some(rest) => rest.is_empty() || rest.starts_with('_') || rest.starts_with('@'),
        None => false,
    }
}

/// How far a file's modification time may lag behind the clock: some milliseconds
/// on Linux, up to two seconds on filesystems that store it coarsely.
const MTIME_SLACK: Duration = Duration::from_secs(2);

/// Delete the rendered files of the given logical titles under
/// `{cache_dir}/{subdir}/{id_type}/`, except those written since the title was
/// purged (or just before, see [`MTIME_SLACK`]). Returns the `cache_value`s of the files removed; a missing directory
/// yields none.
///
/// `titles` maps each bare id to the time of its purge. All titles of an
/// `id_type` share one directory, so this reads the whole of it: about half a
/// second per million files when the OS has it cached, far longer from a slow
/// disk. Hence [`TitleSweeps`], which keeps it off the request path and does many
/// titles in one pass.
pub async fn sweep_title_files(
    cache_dir: &str,
    image_type: ImageType,
    id_type: IdType,
    titles: HashMap<String, SystemTime>,
) -> Result<Vec<String>, AppError> {
    let dir = Path::new(cache_dir).join(image_type.subdir()).join(id_type.as_str());
    // One blocking task, since `tokio::fs` changes threads every few entries.
    tokio::task::spawn_blocking(move || {
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(AppError::Io(e)),
        };
        let ext_suffix = format!(".{}", image_type.ext());
        let mut removed = Vec::new();
        for entry in entries {
            let entry = entry?;
            let file_name = entry.file_name();
            let Some(name) = file_name.to_str() else { continue };
            // Only consider this kind's image files; skips subdirectories/stray files.
            let Some(base) = name.strip_suffix(&ext_suffix) else { continue };
            let Some((_, purged_at)) = titles.iter().find(|(id, _)| title_file_match(base, id)) else { continue };
            let gone = |e: &std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
            match entry.metadata().and_then(|m| m.modified()) {
                Ok(modified) if modified + MTIME_SLACK >= *purged_at => continue,
                Err(e) if gone(&e) => continue,
                _ => {}
            }
            match std::fs::remove_file(entry.path()) {
                Ok(()) => removed.push(base.to_string()),
                Err(e) if gone(&e) => {}
                Err(e) => return Err(AppError::Io(e)),
            }
        }
        Ok(removed)
    })
    .await
    .map_err(|e| AppError::Other(format!("title sweep panicked: {e}")))?
}

/// How long a sweep waits for more titles, so that purging many in a row takes a
/// few directory reads instead of one each.
const SWEEP_DELAY: Duration = Duration::from_secs(2);

type SweepDir = (ImageType, IdType);

/// Purged titles whose files without an `image_meta` row are still to be
/// removed. A purge deletes the files its rows name at once; a file can lack a row
/// when the database was busy or replaced, and only reading the directory finds it.
#[derive(Default)]
pub struct TitleSweeps {
    /// An entry exists while a sweep of that directory is scheduled or running.
    pending: Mutex<HashMap<SweepDir, HashMap<String, SystemTime>>>,
}

impl TitleSweeps {
    /// Queue a title purged at `purged_at`. Returns true when nothing is sweeping
    /// that directory yet, in which case the caller must start [`Self::run`].
    #[must_use]
    pub fn add(&self, image_type: ImageType, id_type: IdType, id_value: &str, purged_at: SystemTime) -> bool {
        let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
        let start = !pending.contains_key(&(image_type, id_type));
        pending.entry((image_type, id_type)).or_default().insert(id_value.to_string(), purged_at);
        start
    }

    /// Titles queued since the last call, or `None` (ending the sweep) if there are none.
    fn take(&self, dir: SweepDir) -> Option<HashMap<String, SystemTime>> {
        let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
        let titles = pending.get_mut(&dir).map(std::mem::take).filter(|titles| !titles.is_empty());
        if titles.is_none() {
            pending.remove(&dir);
        }
        titles
    }

    /// Sweep one directory until no titles are queued for it. A file read back
    /// into `mem_cache` before it was removed is dropped from there too.
    pub async fn run(
        &self,
        cache_dir: &str,
        image_type: ImageType,
        id_type: IdType,
        mem_cache: &moka::future::Cache<String, MemCacheEntry>,
    ) {
        loop {
            tokio::time::sleep(SWEEP_DELAY).await;
            let Some(titles) = self.take((image_type, id_type)) else { return };
            match sweep_title_files(cache_dir, image_type, id_type, titles).await {
                Ok(removed) => {
                    for cache_value in removed {
                        mem_cache.invalidate(&format!("{}/{cache_value}", id_type.as_str())).await;
                    }
                }
                Err(e) => tracing::warn!(error = %e, kind = image_type.label(), "failed to sweep files of purged titles"),
            }
        }
    }
}

/// Delete a single rendered-variant file:
/// `{cache_dir}/{subdir}/{id_type}/{cache_value}.{ext}`. `cache_value` is the
/// full `{id_value}{variant}{suffix}` form. Returns 1 if a file was removed, 0
/// if it didn't exist. [`typed_cache_path`] validates `id_type`/`cache_value`
/// as safe path components.
pub async fn purge_variant_file(
    cache_dir: &str,
    image_type: ImageType,
    id_type: &str,
    cache_value: &str,
) -> Result<u64, AppError> {
    let path = typed_cache_path(cache_dir, image_type, id_type, cache_value)?;
    match fs::remove_file(&path).await {
        Ok(()) => Ok(1),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(0),
        Err(e) => Err(AppError::Io(e)),
    }
}

/// Top-level cache subdirectories holding purgeable contents: rendered images
/// (posters/logos/backdrops/episodes), raw downloads under `base/`, and admin
/// preview thumbnails. All are recreated lazily by [`write`].
const CACHE_SUBDIRS: [&str; 6] = ["posters", "logos", "backdrops", "episodes", "base", "preview"];

/// Filename prefix for cache subdirs that have been renamed aside by
/// [`stage_cache_for_clear`] and are awaiting background removal. The leading
/// dot keeps them out of the way; nothing reads them.
const PURGE_PREFIX: &str = ".purging.";

/// A process-unique token for staged-removal directory names. Combines wall
/// time with a monotonic counter so concurrent clear-alls never collide.
fn purge_stamp() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{nanos}-{n}")
}

/// Clear one cache subdir *instantly* by atomically renaming it to a sibling
/// temp directory (an O(1) operation regardless of how many files it holds).
/// New requests immediately miss and re-render. Returns the staged temp path, or
/// `None` if the subdir doesn't exist. The (potentially slow) recursive removal
/// is the caller's job — typically [`remove_staged_dirs`] on a background task.
pub async fn stage_dir_for_clear(cache_dir: &str, subdir: &str) -> Result<Option<PathBuf>, AppError> {
    let dir = Path::new(cache_dir).join(subdir);
    let tmp = Path::new(cache_dir).join(format!("{PURGE_PREFIX}{subdir}.{}", purge_stamp()));
    match fs::rename(&dir, &tmp).await {
        Ok(()) => Ok(Some(tmp)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(AppError::Io(e)),
    }
}

/// Stage every cache subdir aside for clearing (see [`stage_dir_for_clear`]).
/// Returns the staged temp paths; missing subdirs are skipped.
pub async fn stage_cache_for_clear(cache_dir: &str) -> Result<Vec<PathBuf>, AppError> {
    let mut staged = Vec::new();
    for sub in CACHE_SUBDIRS {
        if let Some(tmp) = stage_dir_for_clear(cache_dir, sub).await? {
            staged.push(tmp);
        }
    }
    Ok(staged)
}

/// Recursively remove staged temp directories. Slow for large caches, so run it
/// off the request path (e.g. `tokio::spawn`). Errors are logged, not returned —
/// any leftovers are swept on the next startup by [`cleanup_staged_dirs`].
pub async fn remove_staged_dirs(dirs: Vec<PathBuf>) {
    for dir in dirs {
        if let Err(e) = fs::remove_dir_all(&dir).await {
            if e.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!(error = %e, dir = %dir.display(), "failed to remove staged cache dir");
            }
        }
    }
}

/// Sweep any staged-removal temp dirs left behind by a crash mid-removal. Call
/// at startup so an interrupted clear-all doesn't leak disk space. A missing
/// `cache_dir` is a no-op.
pub async fn cleanup_staged_dirs(cache_dir: &str) -> Result<(), AppError> {
    let mut read_dir = match fs::read_dir(cache_dir).await {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(AppError::Io(e)),
    };
    let mut leftovers = Vec::new();
    while let Some(entry) = read_dir.next_entry().await? {
        if let Some(name) = entry.file_name().to_str() {
            if name.starts_with(PURGE_PREFIX) {
                leftovers.push(entry.path());
            }
        }
    }
    remove_staged_dirs(leftovers).await;
    Ok(())
}

pub async fn read_meta_db(db: &DatabaseConnection, cache_key: &str) -> Option<String> {
    image_meta::Entity::find_by_id(cache_key)
        .one(db)
        .await
        .ok()
        .flatten()
        .and_then(|m| m.release_date)
}

pub async fn upsert_meta_db(
    db: &DatabaseConnection,
    cache_key: &str,
    release_date: Option<&str>,
    image_type: ImageType,
) -> Result<(), AppError> {
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;

    let model = image_meta::ActiveModel {
        cache_key: Set(cache_key.to_string()),
        release_date: Set(release_date.map(|s| s.to_string())),
        image_type: Set(image_type.db_value().to_string()),
        created_at: Set(now),
        updated_at: Set(now),
    };

    image_meta::Entity::insert(model)
        .on_conflict(
            sea_orm::sea_query::OnConflict::column(image_meta::Column::CacheKey)
                .update_columns([image_meta::Column::ReleaseDate, image_meta::Column::UpdatedAt])
                .to_owned(),
        )
        .exec(db)
        .await?;

    Ok(())
}

/// Read the stored available rating sources for a movie (e.g. `"ilrt"`).
///
/// Returns `None` if no entry exists yet, or if the stored data is stale
/// (using the same decay formula as poster/ratings caches: recent films
/// refresh frequently, films older than `max_age` never go stale).
pub async fn read_available_ratings(
    db: &DatabaseConnection,
    id_key: &str,
    min_stale: u64,
    max_age: u64,
) -> Option<String> {
    let model = available_ratings::Entity::find_by_id(id_key)
        .one(db)
        .await
        .ok()
        .flatten()?;

    let stale_secs = compute_stale_secs(model.release_date.as_deref(), min_stale, max_age);
    // stale_secs == 0 means "never stale" (old film), so always use the fast path
    if stale_secs > 0 {
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let age = now.saturating_sub(u64::try_from(model.updated_at).unwrap_or(0));
        if age > stale_secs {
            return None;
        }
    }

    Some(model.sources)
}

/// Store which rating sources have data for a movie so the hot path can
/// reconstruct the badges cache suffix without external API calls.
pub async fn upsert_available_ratings(
    db: &DatabaseConnection,
    id_key: &str,
    sources: &str,
    release_date: Option<&str>,
) -> Result<(), AppError> {
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;

    let model = available_ratings::ActiveModel {
        id_key: Set(id_key.to_string()),
        sources: Set(sources.to_string()),
        updated_at: Set(now),
        release_date: Set(release_date.map(|s| s.to_string())),
    };

    available_ratings::Entity::insert(model)
        .on_conflict(
            sea_orm::sea_query::OnConflict::column(available_ratings::Column::IdKey)
                .update_columns([
                    available_ratings::Column::Sources,
                    available_ratings::Column::UpdatedAt,
                    available_ratings::Column::ReleaseDate,
                ])
                .to_owned(),
        )
        .exec(db)
        .await?;

    Ok(())
}

/// Parse "YYYY-MM-DD" to Unix epoch seconds. Returns `None` for invalid input.
fn date_str_to_epoch(s: &str) -> Option<u64> {
    let mut parts = s.split('-');
    let year: u64 = parts.next()?.parse().ok()?;
    let month: u64 = parts.next()?.parse().ok()?;
    let day: u64 = parts.next()?.parse().ok()?;
    if !(1..=12).contains(&month) || year < 1970 {
        return None;
    }
    let max_day = max_days_in_month(year, month);
    if !(1..=max_day).contains(&day) {
        return None;
    }

    Some(days_from_epoch(year, month, day) * 86400)
}

fn max_days_in_month(year: u64, month: u64) -> u64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => if is_leap(year) { 29 } else { 28 },
        _ => 0,
    }
}

/// Days from 1970-01-01 to the given date, using a closed-form leap year count.
fn days_from_epoch(year: u64, month: u64, day: u64) -> u64 {
    // Leap years in [1, y] = y/4 - y/100 + y/400
    let leaps_before = |y: u64| y / 4 - y / 100 + y / 400;
    let prev = year - 1;
    let days_to_year = 365 * (year - 1970) + leaps_before(prev) - leaps_before(1969);

    let days_in_month = [0, 31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let mut month_days: u64 = 0;
    for m in 1..month {
        month_days += days_in_month[m as usize] as u64;
    }
    if month > 2 && is_leap(year) {
        month_days += 1;
    }

    days_to_year + month_days + day - 1
}

fn is_leap(y: u64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

/// Compute dynamic stale_secs based on release date.
/// Returns 0 (never stale) for films older than `max_age`.
pub fn compute_stale_secs(
    release_date_str: Option<&str>,
    min_stale: u64,
    max_age: u64,
) -> u64 {
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    let epoch = match release_date_str.and_then(date_str_to_epoch) {
        Some(e) => e,
        None => return min_stale,
    };

    if epoch > now {
        // Unreleased / future film
        return min_stale;
    }

    let film_age = now - epoch;
    if film_age >= max_age {
        return 0; // never stale
    }

    // Linear interpolation: min_stale at age=0, approaches max_age at age=max_age
    min_stale + film_age * (max_age - min_stale) / max_age
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_stale_no_release_date() {
        let result = compute_stale_secs(None, 86400, 31_536_000);
        assert_eq!(result, 86400);
    }

    #[test]
    fn compute_stale_invalid_date() {
        let result = compute_stale_secs(Some("not-a-date"), 86400, 31_536_000);
        assert_eq!(result, 86400);
    }

    #[test]
    fn compute_stale_future_film() {
        let result = compute_stale_secs(Some("2099-01-01"), 86400, 31_536_000);
        assert_eq!(result, 86400);
    }

    #[test]
    fn compute_stale_old_film() {
        // Film from 2000 — age far exceeds max_age of 1 year
        let result = compute_stale_secs(Some("2000-01-01"), 86400, 31_536_000);
        assert_eq!(result, 0);
    }

    #[test]
    fn date_str_to_epoch_known_value() {
        // 1970-01-02 should be exactly 86400 seconds
        assert_eq!(date_str_to_epoch("1970-01-02"), Some(86400));
    }

    #[test]
    fn date_str_to_epoch_epoch_start() {
        assert_eq!(date_str_to_epoch("1970-01-01"), Some(0));
    }

    #[test]
    fn date_str_to_epoch_invalid_month() {
        assert_eq!(date_str_to_epoch("2020-13-01"), None);
    }

    #[test]
    fn date_str_to_epoch_invalid_day() {
        assert_eq!(date_str_to_epoch("2020-01-32"), None);
    }

    #[test]
    fn date_str_to_epoch_pre_epoch() {
        assert_eq!(date_str_to_epoch("1969-01-01"), None);
    }

    #[test]
    fn date_str_to_epoch_feb_30_rejected() {
        assert_eq!(date_str_to_epoch("2020-02-30"), None);
    }

    #[test]
    fn date_str_to_epoch_feb_29_leap_accepted() {
        assert!(date_str_to_epoch("2020-02-29").is_some());
    }

    #[test]
    fn date_str_to_epoch_feb_29_non_leap_rejected() {
        assert_eq!(date_str_to_epoch("2023-02-29"), None);
    }

    #[test]
    fn date_str_to_epoch_apr_31_rejected() {
        assert_eq!(date_str_to_epoch("2020-04-31"), None);
    }

    #[test]
    fn date_str_to_epoch_garbage() {
        assert_eq!(date_str_to_epoch("garbage"), None);
    }

    #[test]
    fn typed_cache_path_poster() {
        let p = typed_cache_path("/tmp/cache", ImageType::Poster, "imdb", "tt1234567").unwrap();
        assert_eq!(p, PathBuf::from("/tmp/cache/posters/imdb/tt1234567.jpg"));
    }

    #[test]
    fn typed_cache_path_logo() {
        let p = typed_cache_path("/tmp/cache", ImageType::Logo, "imdb", "tt1234567").unwrap();
        assert_eq!(p, PathBuf::from("/tmp/cache/logos/imdb/tt1234567.png"));
    }

    #[test]
    fn typed_cache_path_backdrop() {
        let p = typed_cache_path("/tmp/cache", ImageType::Backdrop, "imdb", "tt1234567").unwrap();
        assert_eq!(p, PathBuf::from("/tmp/cache/backdrops/imdb/tt1234567.jpg"));
    }

    #[test]
    fn typed_cache_path_rejects_traversal() {
        assert!(typed_cache_path("/tmp/cache", ImageType::Poster, "imdb", "../../etc/passwd").is_err());
        assert!(typed_cache_path("/tmp/cache", ImageType::Poster, "imdb", "..").is_err());
        assert!(typed_cache_path("/tmp/cache", ImageType::Poster, "imdb", ".").is_err());
        assert!(typed_cache_path("/tmp/cache", ImageType::Poster, "imdb", "").is_err());
        assert!(typed_cache_path("/tmp/cache", ImageType::Poster, "imdb", "foo/bar").is_err());
        assert!(typed_cache_path("/tmp/cache", ImageType::Poster, "imdb", "foo\\bar").is_err());
    }

    #[test]
    fn base_poster_path_strips_leading_slash() {
        let p = base_poster_path("/tmp/cache", "/abc123.jpg", "w500").unwrap();
        assert_eq!(p, PathBuf::from("/tmp/cache/base/posters/w500/abc123.jpg"));
    }

    #[test]
    fn base_poster_path_no_leading_slash() {
        let p = base_poster_path("/tmp/cache", "abc123.jpg", "w500").unwrap();
        assert_eq!(p, PathBuf::from("/tmp/cache/base/posters/w500/abc123.jpg"));
    }

    #[test]
    fn base_poster_path_original_size() {
        let p = base_poster_path("/tmp/cache", "/abc123.jpg", "original").unwrap();
        assert_eq!(p, PathBuf::from("/tmp/cache/base/posters/original/abc123.jpg"));
    }

    #[test]
    fn base_poster_path_rejects_traversal() {
        assert!(base_poster_path("/tmp/cache", "/../etc/passwd", "w500").is_err());
        assert!(base_poster_path("/tmp/cache", "..", "w500").is_err());
        assert!(base_poster_path("/tmp/cache", "", "w500").is_err());
    }

    #[test]
    fn base_poster_path_rejects_invalid_tmdb_size() {
        assert!(base_poster_path("/tmp/cache", "abc123.jpg", "..").is_err());
        assert!(base_poster_path("/tmp/cache", "abc123.jpg", "").is_err());
        assert!(base_poster_path("/tmp/cache", "abc123.jpg", "../etc").is_err());
    }

    #[test]
    fn base_fanart_path_valid() {
        let p = base_fanart_path("/tmp/cache", "12345", "png").unwrap();
        assert_eq!(p, PathBuf::from("/tmp/cache/base/fanart/12345.png"));
    }

    #[test]
    fn base_fanart_path_rejects_traversal() {
        assert!(base_fanart_path("/tmp/cache", "..", "png").is_err());
        assert!(base_fanart_path("/tmp/cache", "12345", "..").is_err());
        assert!(base_fanart_path("/tmp/cache", "", "png").is_err());
        assert!(base_fanart_path("/tmp/cache", "foo/bar", "png").is_err());
    }

    #[test]
    fn preview_path_valid() {
        let p = preview_path("/tmp/cache", ImageType::Poster, "r_imdb", "jpg").unwrap();
        assert_eq!(p, PathBuf::from("/tmp/cache/preview/posters/r_imdb.jpg"));
    }

    #[test]
    fn preview_path_logo() {
        let p = preview_path("/tmp/cache", ImageType::Logo, "r_imdb", "png").unwrap();
        assert_eq!(p, PathBuf::from("/tmp/cache/preview/logos/r_imdb.png"));
    }

    #[test]
    fn preview_path_backdrop() {
        let p = preview_path("/tmp/cache", ImageType::Backdrop, "r_imdb", "jpg").unwrap();
        assert_eq!(p, PathBuf::from("/tmp/cache/preview/backdrops/r_imdb.jpg"));
    }

    #[test]
    fn preview_path_rejects_traversal() {
        assert!(preview_path("/tmp/cache", ImageType::Poster, "..", "jpg").is_err());
        assert!(preview_path("/tmp/cache", ImageType::Poster, "", "jpg").is_err());
        assert!(preview_path("/tmp/cache", ImageType::Poster, "foo", "..").is_err());
    }

    #[test]
    fn image_type_subdir() {
        assert_eq!(ImageType::Poster.subdir(), "posters");
        assert_eq!(ImageType::Logo.subdir(), "logos");
        assert_eq!(ImageType::Backdrop.subdir(), "backdrops");
        assert_eq!(ImageType::Episode.subdir(), "episodes");
    }

    #[test]
    fn image_type_ext() {
        assert_eq!(ImageType::Poster.ext(), "jpg");
        assert_eq!(ImageType::Logo.ext(), "png");
        assert_eq!(ImageType::Backdrop.ext(), "jpg");
        assert_eq!(ImageType::Episode.ext(), "jpg");
    }

    #[test]
    fn image_type_episode_properties() {
        assert_eq!(ImageType::Episode.db_value(), "e");
        assert_eq!(ImageType::Episode.kind_prefix(), "_e");
        assert_eq!(ImageType::Episode.label(), "episode");
        assert_eq!(ImageType::Episode.content_type(), "image/jpeg");
        assert_eq!(ImageType::Episode.strip_ext("still.jpg"), "still");
        assert_eq!(ImageType::Episode.strip_ext("still.png"), "still.png");
    }

    #[test]
    fn typed_cache_path_episode() {
        let p = typed_cache_path("/tmp/cache", ImageType::Episode, "tmdb", "episode-1396-S1E1").unwrap();
        assert_eq!(p, PathBuf::from("/tmp/cache/episodes/tmdb/episode-1396-S1E1.jpg"));
    }

    #[test]
    fn preview_path_episode() {
        let p = preview_path("/tmp/cache", ImageType::Episode, "r_imdb", "jpg").unwrap();
        assert_eq!(p, PathBuf::from("/tmp/cache/preview/episodes/r_imdb.jpg"));
    }

    #[test]
    fn is_leap_year_cases() {
        assert!(is_leap(2000)); // divisible by 400
        assert!(is_leap(2024)); // divisible by 4, not by 100
        assert!(!is_leap(1900)); // divisible by 100, not by 400
        assert!(!is_leap(2023)); // not divisible by 4
    }

    #[test]
    fn title_file_match_anchors_on_delimiter() {
        // Ratings-suffix delimiter (poster default / episode have no variant).
        assert!(title_file_match("tt123@imc", "tt123"));
        // Variant delimiters: language poster, fanart, logo, backdrop.
        assert!(title_file_match("tt123_t_de@imc", "tt123"));
        assert!(title_file_match("tt123_f_tl@imc", "tt123"));
        assert!(title_file_match("tt123_l_t_en@i", "tt123"));
        assert!(title_file_match("tt123_b_t@i.p1", "tt123"));
        // Bare value (no suffix) — never produced in practice, but allowed.
        assert!(title_file_match("tt123", "tt123"));
    }

    #[test]
    fn title_file_match_rejects_sibling_prefix() {
        // The crux: a shorter id must NOT capture a longer one.
        assert!(!title_file_match("tt1234567@imc", "tt123"));
        assert!(!title_file_match("movie-123@i", "movie-12"));
        assert!(!title_file_match("tt124@imc", "tt123"));
        // Unrelated value.
        assert!(!title_file_match("tt999@imc", "tt123"));
    }
}
