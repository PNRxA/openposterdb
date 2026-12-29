use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use axum::http::HeaderValue;
use sea_orm::*;
use sha2::{Digest, Sha256};
use tokio::fs;

use crate::entity::{available_ratings, image_meta};
use crate::error::AppError;

pub struct CacheEntry {
    pub bytes: Vec<u8>,
    pub is_stale: bool,
}

/// The bytes of an image with their strong `ETag`, kept together so that they are
/// hashed once rather than for every request.
#[derive(Clone, Debug)]
pub struct ImageData {
    pub bytes: bytes::Bytes,
    pub etag: HeaderValue,
}

impl From<bytes::Bytes> for ImageData {
    fn from(bytes: bytes::Bytes) -> Self {
        // Half of the hash is plenty to tell the versions of an image apart.
        let hash: String = Sha256::digest(&bytes)[..16].iter().map(|b| format!("{b:02x}")).collect();
        let etag = HeaderValue::from_str(&format!("\"{hash}\"")).expect("hex is valid in a header");
        Self { bytes, etag }
    }
}

impl From<Vec<u8>> for ImageData {
    fn from(bytes: Vec<u8>) -> Self {
        bytes::Bytes::from(bytes).into()
    }
}

#[derive(Clone)]
pub struct MemCacheEntry {
    pub bytes: bytes::Bytes,
    /// See [`ImageData`].
    pub etag: HeaderValue,
    /// Release date stored in `image_meta` for this image. Used to work out the
    /// CDN `max-age`, and in the staleness check when a recheck can't read the
    /// database. Kept here so a memory hit needs no database read.
    pub release_date: Option<std::sync::Arc<str>>,
    pub last_checked: Instant,
    /// Whether the image's CDN address has been recorded, or is about to be, so
    /// that it is written once per time the image enters memory. Shared by all
    /// clones: inserting a changed entry would restart its lifetime, and could
    /// bring back one that was purged meanwhile.
    pub address_known: Arc<AtomicBool>,
}

impl MemCacheEntry {
    pub fn new(bytes: bytes::Bytes, release_date: Option<&str>) -> Self {
        Self::from_image(bytes.into(), release_date)
    }

    pub fn from_image(ImageData { bytes, etag }: ImageData, release_date: Option<&str>) -> Self {
        Self {
            bytes,
            etag,
            release_date: release_date.map(Into::into),
            last_checked: Instant::now(),
            address_known: Default::default(),
        }
    }
}

/// In-memory copy of a title's `available_ratings` row.
#[derive(Clone, Debug)]
pub struct AvailableRatingsEntry {
    /// `None` when the title has no usable row, or is known not to exist any more.
    pub sources: Option<String>,
    /// The row was too old when it was read, and the title hasn't been looked up
    /// again since. The sources still serve to find the image made with them.
    pub is_expired: bool,
    /// The last successful write by this process. `None` when the entry was
    /// loaded from the database or the write failed.
    pub persisted: Option<PersistedRatings>,
}

#[derive(Clone, Debug)]
pub struct PersistedRatings {
    pub release_date: Option<String>,
    pub at: Instant,
}

impl AvailableRatingsEntry {
    /// Whether this process wrote exactly these values less than `window` ago.
    pub fn persisted_within(&self, sources: &str, release_date: Option<&str>, window: std::time::Duration) -> bool {
        self.sources.as_deref() == Some(sources)
            && self
                .persisted
                .as_ref()
                .is_some_and(|p| p.release_date.as_deref() == release_date && p.at.elapsed() < window)
    }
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
    pub const ALL: [ImageType; 4] = [ImageType::Poster, ImageType::Logo, ImageType::Backdrop, ImageType::Episode];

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
    let age = file_age_secs(path).await?;

    Some(CacheEntry {
        bytes,
        is_stale: stale_secs > 0 && age > stale_secs,
    })
}

/// Whether there is a cached file that isn't stale. `stale_secs = 0` means never stale.
pub async fn is_fresh(path: &Path, stale_secs: u64) -> bool {
    file_age_secs(path).await.is_some_and(|age| stale_secs == 0 || age <= stale_secs)
}

/// Whether a cached file is stale, judged from its metadata alone, for callers
/// that already hold its contents. A missing file is not stale.
/// `stale_secs = 0` means never stale, and skips the filesystem altogether.
pub async fn is_stale(path: &Path, stale_secs: u64) -> bool {
    stale_secs > 0 && file_age_secs(path).await.is_some_and(|age| age > stale_secs)
}

/// Seconds since a file was last modified, or `None` if it can't be read.
async fn file_age_secs(path: &Path) -> Option<u64> {
    let modified = fs::metadata(path).await.ok()?.modified().ok()?;
    Some(SystemTime::now().duration_since(modified).unwrap_or_default().as_secs())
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

/// The bare title id at the start of a rendered image's cache value (see
/// [`title_file_match`]).
pub fn title_id(cache_value: &str) -> &str {
    cache_value.split(['_', '@']).next().unwrap_or_default()
}

/// How long a sweep waits for more titles, so that purging many in a row takes a
/// few directory reads instead of one each.
const SWEEP_DELAY: Duration = Duration::from_secs(2);

/// Purged titles whose files without an `image_meta` row are still to be
/// removed. A purge deletes the files its rows name at once; a file can lack a row
/// when the database was busy or replaced, and only reading the directory finds it.
/// All titles of an id type share one directory, so that takes about half a second
/// per million files when the OS has it cached, far longer from a slow disk. Hence
/// it happens in the background, many titles in one pass.
///
/// Until then such a file must not be served, nor may a new render be mistaken for
/// it. So rendered files are read and written through here: while its title is
/// pending, a file counts as absent unless it was written since the purge.
#[derive(Default)]
pub struct TitleSweeps {
    /// Whether `dirs` has any entry, so that nothing is locked when it has none.
    active: AtomicBool,
    /// Directory (`{cache_dir}/{subdir}/{id_type}`) to bare title id. A directory
    /// is present while a sweep of it is scheduled or running.
    dirs: Mutex<HashMap<PathBuf, Titles>>,
}

type Titles = HashMap<String, Arc<Mutex<PurgedTitle>>>;

struct PurgedTitle {
    /// Purged since the last sweep of the directory started.
    queued: bool,
    /// Filename bases written since the purge, and whether that write has finished.
    written: HashMap<String, bool>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl TitleSweeps {
    /// Queue a title of the directory `dir`. Returns true when nothing is sweeping
    /// that directory yet, in which case the caller must start [`Self::run`].
    #[must_use]
    pub fn add(&self, dir: &Path, id_value: &str) -> bool {
        let mut dirs = lock(&self.dirs);
        let start = !dirs.contains_key(dir);
        let title = dirs
            .entry(dir.to_path_buf())
            .or_default()
            .entry(id_value.to_string())
            .or_insert_with(|| Arc::new(Mutex::new(PurgedTitle { queued: true, written: HashMap::new() })));
        let mut title = lock(title);
        title.queued = true;
        title.written.retain(|_, finished| !*finished);
        self.active.store(true, Ordering::Release);
        start
    }

    /// The pending titles that the rendered file `path` belongs to, and its filename base.
    fn titles_of<'a>(&self, path: &'a Path) -> Option<(Vec<Arc<Mutex<PurgedTitle>>>, &'a str)> {
        if !self.active.load(Ordering::Acquire) {
            return None;
        }
        let base = path.file_stem()?.to_str()?;
        let dirs = lock(&self.dirs);
        let titles = dirs.get(path.parent()?)?;
        // The ids that `title_file_match` accepts, looked up rather than searched for.
        let ends = base.match_indices(['_', '@']).map(|(end, _)| end).chain([base.len()]);
        Some((ends.filter_map(|end| titles.get(&base[..end]).cloned()).collect(), base))
    }

    /// Whether the rendered file `path`, if there is one, dates from before a purge
    /// of its title and only awaits removal.
    pub fn is_purged(&self, path: &Path) -> bool {
        self.titles_of(path).is_some_and(|(titles, base)| {
            titles.iter().any(|title| lock(title).written.get(base) != Some(&true))
        })
    }

    /// [`read`] a rendered file, unless it [`is purged`](Self::is_purged).
    pub async fn read(&self, path: &Path, stale_secs: u64) -> Option<CacheEntry> {
        if self.is_purged(path) {
            return None;
        }
        read(path, stale_secs).await
    }

    /// Write a rendered file, keeping it safe from a sweep of its title.
    pub async fn write(self: &Arc<Self>, path: &Path, bytes: bytes::Bytes) -> Result<(), AppError> {
        let sweeps = self.clone();
        let path = path.to_path_buf();
        // One blocking task, which runs to its end even if the request is dropped.
        tokio::task::spawn_blocking(move || {
            let pending = sweeps.titles_of(&path);
            let mark = |finished: Option<bool>| {
                if let Some((titles, base)) = &pending {
                    for title in titles {
                        let written = &mut lock(title).written;
                        match finished {
                            Some(finished) => written.insert((*base).to_owned(), finished),
                            None => written.remove(*base),
                        };
                    }
                }
            };
            mark(Some(false));
            let result = path
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(&path, &bytes));
            mark(result.is_ok().then_some(true));
            result.map_err(AppError::Io)
        })
        .await
        .map_err(|e| AppError::Other(format!("cache write panicked: {e}")))?
    }

    /// Sweep one directory until no titles are queued for it. `ext` is that of its
    /// images. A file read into `mem_cache` just before its title was purged is
    /// dropped from there too.
    pub async fn run(&self, dir: &Path, ext: &'static str, mem_cache: &moka::future::Cache<String, MemCacheEntry>) {
        let id_type = dir.file_name().unwrap_or_default().to_string_lossy();
        loop {
            tokio::time::sleep(SWEEP_DELAY).await;
            match sweep_title_files(dir, ext, self.begin(dir)).await {
                Ok(removed) => {
                    for cache_value in removed {
                        mem_cache.invalidate(&format!("{id_type}/{cache_value}")).await;
                    }
                }
                Err(e) => tracing::warn!(error = %e, dir = %dir.display(), "failed to sweep files of purged titles"),
            }
            if self.finish(dir) {
                return;
            }
        }
    }

    /// The titles for a sweep of `dir` that starts now.
    fn begin(&self, dir: &Path) -> Titles {
        let titles = lock(&self.dirs).get(dir).cloned().unwrap_or_default();
        for title in titles.values() {
            lock(title).queued = false;
        }
        titles
    }

    /// Forget the titles that the sweep of `dir` has dealt with: all but those purged
    /// again meanwhile, and those with a write under way, whose file may still be the
    /// old one. Returns true if none are left, which ends the sweep.
    fn finish(&self, dir: &Path) -> bool {
        let mut dirs = lock(&self.dirs);
        if let Some(titles) = dirs.get_mut(dir) {
            titles.retain(|_, title| {
                let title = lock(title);
                title.queued || title.written.values().any(|finished| !finished)
            });
            if !titles.is_empty() {
                return false;
            }
            dirs.remove(dir);
        }
        self.active.store(!dirs.is_empty(), Ordering::Release);
        true
    }
}

/// Delete the files of the given purged titles in `dir`, except those written since
/// the purge. Returns the filename bases of the files removed; a missing directory
/// yields none.
async fn sweep_title_files(dir: &Path, ext: &'static str, titles: Titles) -> Result<Vec<String>, AppError> {
    let dir = dir.to_path_buf();
    // One blocking task, since `tokio::fs` changes threads every few entries.
    tokio::task::spawn_blocking(move || {
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(AppError::Io(e)),
        };
        let mut removed = Vec::new();
        for entry in entries {
            let file_name = entry?.file_name();
            let Some(name) = file_name.to_str() else { continue };
            // Only consider this kind's image files; skips subdirectories/stray files.
            let Some(base) = name.strip_suffix(ext).and_then(|name| name.strip_suffix('.')) else { continue };
            for (_, title) in titles.iter().filter(|(id, _)| title_file_match(base, id)) {
                // Held while deleting, so that a new render of this title is written
                // either before (and is spared) or after.
                let title = lock(title);
                if title.written.contains_key(base) {
                    continue;
                }
                match std::fs::remove_file(dir.join(name)) {
                    Ok(()) => removed.push(base.to_string()),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(AppError::Io(e)),
                }
            }
        }
        Ok(removed)
    })
    .await
    .map_err(|e| AppError::Other(format!("title sweep panicked: {e}")))?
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
    use std::sync::atomic::AtomicU64;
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

/// The stored row for a cache key, treating a failed read as no row.
pub async fn read_meta_db(db: &DatabaseConnection, cache_key: &str) -> Option<image_meta::Model> {
    try_read_meta_db(db, cache_key).await.ok().flatten()
}

/// Like [`read_meta_db`], for callers that must tell a failed read apart from a
/// missing row.
pub async fn try_read_meta_db(db: &DatabaseConnection, cache_key: &str) -> Result<Option<image_meta::Model>, AppError> {
    Ok(image_meta::Entity::find_by_id(cache_key).one(db).await?)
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
        // A new row has no address yet; an existing one keeps its own.
        cdn_settings_id: NotSet,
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

/// A title's `available_ratings` row.
pub struct StoredRatings {
    /// Rating sources that have data for the title (e.g. `"ilrt"`).
    pub sources: String,
    /// The row is old enough that the title may have other sources by now. This uses
    /// the same decay formula as poster/ratings caches: rows of recent films expire
    /// sooner, those of films older than `max_age` never.
    pub is_expired: bool,
}

/// Read the stored available rating sources for a movie. Returns `None` if there is
/// no entry yet, or it can't be read.
pub async fn read_available_ratings(
    db: &DatabaseConnection,
    id_key: &str,
    min_stale: u64,
    max_age: u64,
) -> Option<StoredRatings> {
    let model = available_ratings::Entity::find_by_id(id_key)
        .one(db)
        .await
        .ok()
        .flatten()?;

    let stale_secs = compute_stale_secs(model.release_date.as_deref(), min_stale, max_age);
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let age = now.saturating_sub(u64::try_from(model.updated_at).unwrap_or(0));

    Some(StoredRatings {
        sources: model.sources,
        // stale_secs == 0 means "never stale" (old film)
        is_expired: stale_secs > 0 && age > stale_secs,
    })
}

/// The stored rating sources of a title, however old the row is. A failed read is
/// an error, so that it isn't taken for a missing row.
pub async fn read_stored_ratings(db: &DatabaseConnection, id_key: &str) -> Result<Option<String>, AppError> {
    let row = available_ratings::Entity::find_by_id(id_key).one(db).await?;
    Ok(row.map(|m| m.sources))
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

/// Parse "YYYY-MM-DD" to Unix epoch seconds, negative before 1970.
/// Returns `None` for invalid input.
fn date_str_to_epoch(s: &str) -> Option<i64> {
    let mut parts = s.split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: i64 = parts.next()?.parse().ok()?;
    let day: i64 = parts.next()?.parse().ok()?;
    // Four-digit years only: placeholders like 0000-00-00 or 0001-01-01 stay
    // unknown, and the arithmetic below can't overflow.
    if !(1000..=9999).contains(&year) || !(1..=12).contains(&month) {
        return None;
    }
    let max_day = max_days_in_month(year, month);
    if !(1..=max_day).contains(&day) {
        return None;
    }

    Some(days_from_epoch(year, month, day) * 86400)
}

fn max_days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => if is_leap(year) { 29 } else { 28 },
        _ => 0,
    }
}

/// Days from 1970-01-01 to the given date (negative before it), using a closed-form leap year count.
fn days_from_epoch(year: i64, month: i64, day: i64) -> i64 {
    // Leap years in [1, y] = y/4 - y/100 + y/400
    let leaps_before = |y: i64| y / 4 - y / 100 + y / 400;
    let prev = year - 1;
    let days_to_year = 365 * (year - 1970) + leaps_before(prev) - leaps_before(1969);

    let days_in_month = [0, 31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let mut month_days = 0;
    for m in 1..month {
        month_days += days_in_month[m as usize];
    }
    if month > 2 && is_leap(year) {
        month_days += 1;
    }

    days_to_year + month_days + day - 1
}

fn is_leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

/// Compute dynamic stale_secs based on release date.
/// Released films get `min_stale` plus a quarter of their age.
/// Returns 0 (never stale) for films older than `max_age`.
pub fn compute_stale_secs(
    release_date_str: Option<&str>,
    min_stale: u64,
    max_age: u64,
) -> u64 {
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;

    let epoch = match release_date_str.and_then(date_str_to_epoch) {
        Some(e) => e,
        None => return min_stale,
    };

    if epoch > now {
        // Unreleased / future film
        return min_stale;
    }

    let film_age = (now - epoch) as u64;
    if film_age >= max_age {
        return 0; // never stale
    }

    // Must grow clearly slower than the film's age. An image made after release is
    // always younger than its film, so it would never reach an interval close to it.
    min_stale + film_age / 4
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
        for date in ["not-a-date", "", "1969-02-30", "0000-00-00", "0001-01-01"] {
            assert_eq!(compute_stale_secs(Some(date), 86400, 31_536_000), 86400, "{date:?}");
        }
    }

    #[test]
    fn compute_stale_future_film() {
        let result = compute_stale_secs(Some("2099-01-01"), 86400, 31_536_000);
        assert_eq!(result, 86400);
    }

    #[test]
    fn compute_stale_old_film() {
        // Films older than max_age (1 year) → never stale
        for date in ["2000-01-01", "1970-01-01", "1969-12-31", "1902-09-01"] {
            assert_eq!(compute_stale_secs(Some(date), 86400, 31_536_000), 0, "{date}");
        }
    }

    const DAY: u64 = 86400;
    const YEAR: u64 = 365 * DAY;

    /// Interval for a title released `days` days ago, under the default config.
    fn stale_secs_released(days: u64) -> u64 {
        compute_stale_secs(Some(&date_days_ago(days)), DAY, YEAR)
    }

    fn date_days_ago(days: u64) -> String {
        (chrono::Utc::now() - chrono::Duration::days(days as i64)).format("%Y-%m-%d").to_string()
    }

    #[test]
    fn image_made_after_release_goes_stale_before_the_title_is_old() {
        // Stop short of max_age, from when on images are kept for good.
        let intervals: Vec<u64> = (0..=360).map(stale_secs_released).collect();
        let never_stale: Vec<u64> = (0..=200)
            .filter(|&written| {
                !(written..=360).any(|read| {
                    let stale_secs = intervals[read as usize];
                    stale_secs > 0 && (read - written) * DAY > stale_secs
                })
            })
            .collect();
        assert!(never_stale.is_empty(), "never stale when written this many days after release: {never_stale:?}");
    }

    #[test]
    fn compute_stale_grows_with_film_age() {
        let intervals: Vec<u64> = (0..=360).map(stale_secs_released).collect();
        // Not below min_stale, so a new file is never stale.
        assert!(intervals.iter().all(|&s| s >= DAY), "{intervals:?}");
        assert!(intervals.is_sorted(), "{intervals:?}");
        assert!(intervals[360] > intervals[0], "{intervals:?}");
    }

    #[test]
    fn compute_stale_from_max_age_on() {
        assert_eq!(stale_secs_released(365), 0);
        assert_ne!(stale_secs_released(363), 0);
    }

    #[test]
    fn compute_stale_max_age_below_min_stale() {
        // A possible, if odd, configuration: it must not underflow.
        let result = compute_stale_secs(Some(&date_days_ago(5)), 30 * DAY, 10 * DAY);
        assert!(result >= 30 * DAY, "{result}");
    }

    #[test]
    fn compute_stale_pre_epoch_film_younger_than_max_age() {
        let max_age = 130 * 31_536_000;
        let result = compute_stale_secs(Some("1969-12-31"), 86400, max_age);
        assert!(result > 86400 && result < max_age, "{result}");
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
        assert_eq!(date_str_to_epoch("1969-12-31"), Some(-86400));
        assert_eq!(date_str_to_epoch("1969-01-01"), Some(-31_536_000));
        assert_eq!(date_str_to_epoch("1968-03-01"), Some(-57_974_400));
        assert_eq!(date_str_to_epoch("1968-02-29"), Some(-58_060_800));
        assert_eq!(date_str_to_epoch("1902-09-01"), Some(-2_124_921_600));
        assert_eq!(date_str_to_epoch("1900-02-29"), None);
    }

    #[test]
    fn date_str_to_epoch_year_out_of_range() {
        for date in ["0000-00-00", "0001-01-01", "69-12-31", "999-12-31", "10000-01-01"] {
            assert_eq!(date_str_to_epoch(date), None, "{date}");
        }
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

    fn poster(dir: &Path, value: &str) -> PathBuf {
        dir.join(format!("{value}.jpg"))
    }

    #[tokio::test]
    async fn purged_file_counts_as_absent_until_rendered_again() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let sweeps = Arc::new(TitleSweeps::default());
        let (old, other) = (poster(dir, "tt1@i.zm"), poster(dir, "tt12@i.zm"));
        for path in [&old, &other] {
            std::fs::write(path, b"old").unwrap();
            assert!(sweeps.read(path, 0).await.is_some(), "nothing purged");
        }

        assert!(sweeps.add(dir, "tt1"), "starts the sweep");
        assert!(sweeps.read(&old, 0).await.is_none());
        assert!(sweeps.read(&other, 0).await.is_some(), "another title");
        sweeps.write(&old, "new".into()).await.unwrap();
        assert_eq!(sweeps.read(&old, 0).await.unwrap().bytes, b"new");

        assert!(!sweeps.add(dir, "tt1"), "joins the sweep");
        assert!(sweeps.is_purged(&old), "purged again");
    }

    #[tokio::test]
    async fn purge_stays_in_effect_until_its_sweep_has_finished() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let sweeps = Arc::new(TitleSweeps::default());
        let (one, two) = (poster(dir, "tt1@i"), poster(dir, "tt2@i"));
        for path in [&one, &two] {
            std::fs::write(path, b"old").unwrap();
        }

        assert!(sweeps.add(dir, "tt1"));
        let titles = sweeps.begin(dir);
        assert!(sweeps.is_purged(&one), "being swept");
        assert!(!sweeps.add(dir, "tt2"), "queued during the sweep");
        assert_eq!(sweep_title_files(dir, "jpg", titles).await.unwrap(), ["tt1@i"]);
        assert!(!sweeps.finish(dir), "tt2 is left");
        assert!(two.exists() && sweeps.is_purged(&two));

        let titles = sweeps.begin(dir);
        assert_eq!(sweep_title_files(dir, "jpg", titles).await.unwrap(), ["tt2@i"]);
        assert!(sweeps.finish(dir));
        assert!(!sweeps.active.load(Ordering::Acquire), "no more locking");
        assert!(sweeps.add(dir, "tt1"), "starts a new sweep");
    }

    /// A file being written may still hold the old image, so its title stays pending.
    #[tokio::test]
    async fn sweep_waits_for_a_write_under_way() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let sweeps = Arc::new(TitleSweeps::default());
        let path = poster(dir, "tt1@i");
        std::fs::write(&path, b"old").unwrap();
        assert!(sweeps.add(dir, "tt1"));

        let mark = |finished| {
            let (titles, base) = sweeps.titles_of(&path).unwrap();
            lock(&titles[0]).written.insert(base.to_owned(), finished);
        };
        mark(false);
        assert!(sweep_title_files(dir, "jpg", sweeps.begin(dir)).await.unwrap().is_empty());
        assert!(!sweeps.finish(dir));
        assert!(sweeps.is_purged(&path));
        mark(true);
        assert!(!sweeps.is_purged(&path));
        assert!(sweeps.finish(dir));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn sweep_never_deletes_a_file_written_meanwhile() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let sweeps = Arc::new(TitleSweeps::default());
        let paths: Vec<_> = (0..200).map(|n| poster(dir, &format!("tt1@{n}"))).collect();
        for _ in 0..10 {
            for path in &paths {
                std::fs::write(path, b"old").unwrap();
            }
            let _ = sweeps.add(dir, "tt1");
            let titles = sweeps.begin(dir);
            let dir = dir.to_path_buf();
            let sweep = tokio::spawn(async move { sweep_title_files(&dir, "jpg", titles).await });
            for path in &paths {
                sweeps.write(path, "new".into()).await.unwrap();
            }
            sweep.await.unwrap().unwrap();
            for path in &paths {
                assert_eq!(std::fs::read(path).unwrap(), b"new");
            }
        }
    }
}
