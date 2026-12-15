use crate::error::AppError;
use crate::services::mdblist::{mdblist_kind, MdblistClient};
use crate::services::tmdb::TmdbClient;
use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdType {
    Imdb,
    Tmdb,
    Tvdb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaType {
    Movie,
    Tv,
    Episode,
}

#[derive(Debug, Clone)]
pub struct EpisodeInfo {
    pub show_tmdb_id: u64,
    pub season_number: u32,
    pub episode_number: u32,
    pub still_path: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ResolvedId {
    pub imdb_id: Option<String>,
    pub tmdb_id: u64,
    pub tvdb_id: Option<u64>,
    pub media_type: MediaType,
    pub poster_path: Option<String>,
    pub release_date: Option<String>,
    pub episode: Option<EpisodeInfo>,
}

pub fn format_tmdb_id_value(tmdb_id: u64, media_type: &MediaType, episode: Option<&EpisodeInfo>) -> String {
    match media_type {
        MediaType::Movie => format!("movie-{tmdb_id}"),
        MediaType::Tv => format!("series-{tmdb_id}"),
        MediaType::Episode => match episode {
            Some(ep) => format!("episode-{}-S{}E{}", ep.show_tmdb_id, ep.season_number, ep.episode_number),
            None => format!("series-{tmdb_id}"),
        },
    }
}

impl IdType {
    pub fn parse(s: &str) -> Result<Self, AppError> {
        match s {
            "imdb" => Ok(IdType::Imdb),
            "tmdb" => Ok(IdType::Tmdb),
            "tvdb" => Ok(IdType::Tvdb),
            other => Err(AppError::InvalidIdType(other.to_string())),
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Imdb => "imdb",
            Self::Tmdb => "tmdb",
            Self::Tvdb => "tvdb",
        }
    }
}

#[derive(Debug, Deserialize)]
struct FindResult {
    #[serde(default)]
    movie_results: Vec<FindEntry>,
    #[serde(default)]
    tv_results: Vec<FindEntry>,
    #[serde(default)]
    tv_episode_results: Vec<EpisodeFindEntry>,
}

#[derive(Debug, Deserialize)]
struct EpisodeFindEntry {
    show_id: u64,
    season_number: u32,
    episode_number: u32,
    still_path: Option<String>,
}

#[derive(Debug, Deserialize)]
struct FindEntry {
    id: u64,
    poster_path: Option<String>,
    release_date: Option<String>,
    first_air_date: Option<String>,
    #[serde(default)]
    popularity: f64,
}

/// What the caller wants a bare TVDB id to mean. TVDB series and episode ids
/// are separate namespaces, so one number can be both (e.g. 79168 is Friends
/// and also a Quantum Leap episode); the endpoint decides which wins. IMDb ids
/// are one namespace and TMDB ids are prefixed, so only bare TVDB ids care.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolvePreference {
    /// Poster / logo / backdrop: series, then movie, then episode.
    Series,
    /// Episode endpoint: episode, then series, then movie.
    Episode,
}

impl ResolvePreference {
    pub const ALL: [Self; 2] = [Self::Series, Self::Episode];
}

/// `id_cache` key for an id resolved under `preference`. Only bare TVDB ids
/// resolve differently per preference, so only they get a distinct episode
/// key; everything else shares the plain `{id_type}/{id_value}` key.
pub fn id_cache_key(id_type: IdType, id_value: &str, preference: ResolvePreference) -> String {
    let bare_tvdb = id_type == IdType::Tvdb && !id_value.starts_with("episode-");
    if bare_tvdb && preference == ResolvePreference::Episode {
        format!("{}:episode/{id_value}", id_type.as_str())
    } else {
        format!("{}/{id_value}", id_type.as_str())
    }
}

/// Every `id_cache` key an id may be stored under, for invalidation.
pub fn id_cache_keys(id_type: IdType, id_value: &str) -> Vec<String> {
    let mut keys: Vec<String> = ResolvePreference::ALL
        .iter()
        .map(|&p| id_cache_key(id_type, id_value, p))
        .collect();
    keys.dedup();
    keys
}

/// Cross-reference consulted when TMDB's `/find` has no match for an IMDb id.
///
/// TMDB's IMDb mapping is missing for some titles (notably anthology series —
/// issue #86), so `/find` comes back empty even though TMDB has the title.
/// MDBList is keyed by IMDb id and reports the TMDB id, so when it is
/// configured it fills the gap. Without it, resolution behaves as before (404).
#[derive(Clone, Copy)]
pub struct ImdbFallback<'a> {
    pub mdblist: Option<&'a MdblistClient>,
    /// Lookups MDBList definitively answered with no usable match, keyed by
    /// [`imdb_fallback_miss_key`], so an unresolvable id doesn't spend MDBList
    /// quota on every request. Transient failures are not recorded here.
    pub misses: &'a moka::future::Cache<String, ()>,
}

/// Key in [`ImdbFallback::misses`] for an MDBList `kind` (`show`/`movie`) lookup.
pub fn imdb_fallback_miss_key(kind: &str, imdb_id: &str) -> String {
    format!("{kind}:{imdb_id}")
}

pub async fn resolve(
    id_type: IdType,
    id_value: &str,
    preference: ResolvePreference,
    tmdb: &TmdbClient,
    fallback: ImdbFallback<'_>,
    cache: &moka::future::Cache<String, ResolvedId>,
) -> Result<ResolvedId, AppError> {
    let key = id_cache_key(id_type, id_value, preference);
    let tmdb = tmdb.clone();
    let mdblist = fallback.mdblist.cloned();
    let misses = fallback.misses.clone();
    let id_value = id_value.to_owned();
    cache
        .try_get_with(key, async move {
            let fallback = ImdbFallback { mdblist: mdblist.as_ref(), misses: &misses };
            match id_type {
                IdType::Imdb => resolve_imdb(&id_value, &tmdb, fallback).await,
                IdType::Tmdb => resolve_tmdb(&id_value, &tmdb).await,
                IdType::Tvdb => resolve_tvdb(&id_value, preference, &tmdb).await,
            }
        })
        .await
        .map_err(AppError::from_cached)
}

async fn resolve_imdb(imdb_id: &str, tmdb: &TmdbClient, fallback: ImdbFallback<'_>) -> Result<ResolvedId, AppError> {
    // Handle episode format: episode-{series_imdb_id}-S{season}E{episode}
    if let Some(rest) = imdb_id.strip_prefix("episode-") {
        return resolve_imdb_episode(rest, imdb_id, tmdb, fallback).await;
    }

    let result: FindResult = tmdb
        .get(&format!("/find/{imdb_id}"), &[("external_source", "imdb_id")])
        .await?;

    // Check episode results first — an episode IMDb ID is unambiguous.
    if let Some(ep) = result.tv_episode_results.first() {
        return resolve_episode_details(tmdb, ep.show_id, ep.season_number, ep.episode_number, ep.still_path.clone(), Some(imdb_id.to_string())).await;
    }

    // Pick the most popular entry across all movie and TV results.
    let best_movie = result.movie_results.iter().max_by(|a, b| a.popularity.total_cmp(&b.popularity));
    let best_tv = result.tv_results.iter().max_by(|a, b| a.popularity.total_cmp(&b.popularity));

    // When both exist, pick the one with higher popularity.
    // Fall back to movie-first ordering when popularity is equal.
    let pick_movie = match (best_movie, best_tv) {
        (Some(m), Some(t)) => m.popularity >= t.popularity,
        (Some(_), None) => true,
        (None, Some(_)) => false,
        (None, None) => false,
    };

    if pick_movie {
        if let Some(movie) = best_movie {
            return Ok(ResolvedId {
                imdb_id: Some(imdb_id.to_string()),
                tmdb_id: movie.id,
                tvdb_id: None,
                media_type: MediaType::Movie,
                poster_path: movie.poster_path.clone(),
                release_date: movie.release_date.clone(),
                episode: None,
            });
        }
    }
    if let Some(tv) = best_tv {
        return Ok(ResolvedId {
            imdb_id: Some(imdb_id.to_string()),
            tmdb_id: tv.id,
            tvdb_id: None,
            media_type: MediaType::Tv,
            poster_path: tv.poster_path.clone(),
            release_date: tv.first_air_date.clone(),
            episode: None,
        });
    }
    // TMDB has nothing mapped to this IMDb id. Series first: the titles TMDB
    // fails to map are mostly (anthology) series.
    if let Some(resolved) = resolve_imdb_via_fallback(imdb_id, &[MediaType::Tv, MediaType::Movie], tmdb, fallback).await? {
        return Ok(resolved);
    }
    Err(AppError::IdNotFound(format!("{imdb_id} (not found on TMDB)")))
}

/// Outcome of one MDBList cross-reference lookup.
enum FallbackLookup {
    Found(ResolvedId),
    /// A definitive "no usable match" — safe to remember.
    Miss,
    /// MDBList itself failed (timeout, 5xx, 429, auth) — not remembered.
    Failed,
}

/// Map an IMDb id TMDB's `/find` couldn't to a TMDB title through MDBList,
/// trying each of `kinds` in order. `Ok(None)` when no fallback is configured
/// or nothing matched; only TMDB failures while confirming a candidate are
/// returned as errors (as they would be anywhere else in resolution).
async fn resolve_imdb_via_fallback(
    imdb_id: &str,
    kinds: &[MediaType],
    tmdb: &TmdbClient,
    fallback: ImdbFallback<'_>,
) -> Result<Option<ResolvedId>, AppError> {
    let Some(mdblist) = fallback.mdblist else {
        return Ok(None);
    };
    for kind in kinds {
        let miss_key = imdb_fallback_miss_key(mdblist_kind(kind)?, imdb_id);
        if fallback.misses.contains_key(&miss_key) {
            continue;
        }
        match lookup_imdb_on_mdblist(imdb_id, *kind, mdblist, tmdb).await? {
            FallbackLookup::Found(resolved) => {
                tracing::info!(imdb_id, tmdb_id = resolved.tmdb_id, media_type = ?resolved.media_type, "resolved IMDb id via MDBList (TMDB /find had no match)");
                return Ok(Some(resolved));
            }
            FallbackLookup::Miss => fallback.misses.insert(miss_key, ()).await,
            FallbackLookup::Failed => {}
        }
    }
    Ok(None)
}

async fn lookup_imdb_on_mdblist(
    imdb_id: &str,
    kind: MediaType,
    mdblist: &MdblistClient,
    tmdb: &TmdbClient,
) -> Result<FallbackLookup, AppError> {
    let resp = match mdblist.get_ratings(imdb_id, &kind).await {
        Ok(resp) => resp,
        Err(AppError::Api(e)) if e.status() == Some(reqwest::StatusCode::NOT_FOUND) => {
            return Ok(FallbackLookup::Miss);
        }
        Err(e) => {
            tracing::warn!(imdb_id, media_type = ?kind, "mdblist id fallback lookup failed: {e}");
            return Ok(FallbackLookup::Failed);
        }
    };

    // TMDB movie and TV ids are separate namespaces: a show's TMDB id looked
    // up as a movie is some unrelated film. Reject an answer MDBList labels as
    // the other kind of title.
    let other_kind = match kind {
        MediaType::Movie => "show",
        _ => "movie",
    };
    if resp.media_type.as_deref() == Some(other_kind) {
        return Ok(FallbackLookup::Miss);
    }
    let Some(tmdb_id) = resp.ids.tmdb else {
        return Ok(FallbackLookup::Miss);
    };

    // Confirm the candidate on TMDB, which also supplies the poster.
    let mut resolved = match tmdb_details(kind, tmdb_id, tmdb).await {
        Ok(resolved) => resolved,
        Err(AppError::IdNotFound(_)) => return Ok(FallbackLookup::Miss),
        Err(e) => return Err(e),
    };
    // If TMDB maps the title to a different IMDb id, MDBList's answer is wrong.
    if resolved.imdb_id.as_deref().is_some_and(|id| !id.eq_ignore_ascii_case(imdb_id)) {
        return Ok(FallbackLookup::Miss);
    }
    resolved.imdb_id = Some(imdb_id.to_string());
    resolved.tvdb_id = resolved.tvdb_id.or(resp.ids.tvdb);
    Ok(FallbackLookup::Found(resolved))
}

async fn resolve_tmdb(id_value: &str, tmdb: &TmdbClient) -> Result<ResolvedId, AppError> {
    // Handle episode format: episode-{show_id}-S{season}E{episode}
    if let Some(rest) = id_value.strip_prefix("episode-") {
        return resolve_tmdb_episode(rest, id_value, tmdb).await;
    }

    let (media_type, tmdb_id) = if let Some(rest) = id_value.strip_prefix("movie-") {
        (MediaType::Movie, rest.parse::<u64>().map_err(|_| AppError::InvalidIdType(id_value.to_string()))?)
    } else if let Some(rest) = id_value.strip_prefix("series-") {
        (MediaType::Tv, rest.parse::<u64>().map_err(|_| AppError::InvalidIdType(id_value.to_string()))?)
    } else {
        return Err(AppError::InvalidIdType(format!(
            "tmdb id must be prefixed with movie-, series-, or episode-: {id_value}"
        )));
    };
    tmdb_details(media_type, tmdb_id, tmdb).await
}

/// Fetch a movie or series by TMDB id and build its `ResolvedId`.
async fn tmdb_details(media_type: MediaType, tmdb_id: u64, tmdb: &TmdbClient) -> Result<ResolvedId, AppError> {
    #[derive(Deserialize)]
    struct Details {
        imdb_id: Option<String>,
        poster_path: Option<String>,
        release_date: Option<String>,
        first_air_date: Option<String>,
        #[serde(default)]
        external_ids: Option<ExternalIds>,
    }
    #[derive(Deserialize)]
    struct ExternalIds {
        imdb_id: Option<String>,
        tvdb_id: Option<u64>,
    }

    let path = match media_type {
        MediaType::Movie => format!("/movie/{tmdb_id}"),
        MediaType::Tv => format!("/tv/{tmdb_id}?append_to_response=external_ids"),
        MediaType::Episode => return Err(AppError::Other("unexpected Episode media type in tmdb_details".into())),
    };
    let details: Details = tmdb.get(&path, &[]).await?;

    // TMDB returns an empty string (not null) for titles it hasn't cross-referenced
    // to IMDb; treat that as absent so downstream MDBList/Trakt/OMDb lookups take
    // their TMDB-id fallback or skip cleanly instead of querying with a blank id.
    let imdb_id = details
        .imdb_id
        .or_else(|| details.external_ids.as_ref().and_then(|e| e.imdb_id.clone()))
        .filter(|s| !s.is_empty());

    let tvdb_id = details.external_ids.as_ref().and_then(|e| e.tvdb_id);

    let release_date = match media_type {
        MediaType::Movie => details.release_date,
        MediaType::Tv => details.first_air_date,
        MediaType::Episode => return Err(AppError::Other("unexpected Episode media type in tmdb_details".into())),
    };

    Ok(ResolvedId {
        imdb_id,
        tmdb_id,
        tvdb_id,
        media_type,
        poster_path: details.poster_path,
        release_date,
        episode: None,
    })
}

/// Parse the `{show_id}-S{season}E{episode}` portion of an episode ID.
/// Returns `(show_id, season, episode)` on success.
fn parse_episode_id(rest: &str, id_value: &str) -> Result<(u64, u32, u32), AppError> {
    let (id_str, season, episode) = parse_episode_external(rest, id_value)?;
    let show_id = id_str
        .parse::<u64>()
        .map_err(|_| AppError::InvalidIdType(id_value.to_string()))?;
    Ok((show_id, season, episode))
}

/// Parse `episode-{show_id}-S{season}E{episode}` and resolve via TMDB.
async fn resolve_tmdb_episode(rest: &str, id_value: &str, tmdb: &TmdbClient) -> Result<ResolvedId, AppError> {
    let (show_id, season, episode) = parse_episode_id(rest, id_value)?;
    resolve_episode_details(tmdb, show_id, season, episode, None, None).await
}

/// Shared helper: fetch episode details from TMDB and build a `ResolvedId`.
///
/// Called by all three resolvers (IMDb, TMDB, TVDB) after they determine the
/// show ID and season/episode numbers. `hint_still_path` and `hint_imdb_id` are
/// values already known from the `/find` response (if any) to avoid redundant lookups.
async fn resolve_episode_details(
    tmdb: &TmdbClient,
    show_tmdb_id: u64,
    season: u32,
    episode: u32,
    hint_still_path: Option<String>,
    hint_imdb_id: Option<String>,
) -> Result<ResolvedId, AppError> {
    #[derive(Deserialize)]
    struct EpDetails {
        still_path: Option<String>,
        air_date: Option<String>,
        #[serde(default)]
        external_ids: Option<EpExternalIds>,
    }
    #[derive(Deserialize)]
    struct EpExternalIds {
        imdb_id: Option<String>,
        tvdb_id: Option<u64>,
    }

    let details: EpDetails = tmdb
        .get(
            &format!("/tv/{show_tmdb_id}/season/{season}/episode/{episode}"),
            &[("append_to_response", "external_ids")],
        )
        .await?;

    let imdb_id = hint_imdb_id
        .or_else(|| details.external_ids.as_ref().and_then(|e| e.imdb_id.clone()))
        .filter(|s| !s.is_empty());
    let tvdb_id = details.external_ids.as_ref().and_then(|e| e.tvdb_id);
    let still_path = hint_still_path.or(details.still_path.clone());

    // Use still_path as poster_path; fallback to series poster if no still
    let poster_path = if still_path.is_some() {
        still_path.clone()
    } else {
        #[derive(Deserialize)]
        struct ShowInfo {
            poster_path: Option<String>,
        }
        let show: ShowInfo = tmdb.get(&format!("/tv/{show_tmdb_id}"), &[]).await?;
        show.poster_path
    };

    Ok(ResolvedId {
        imdb_id,
        tmdb_id: show_tmdb_id,
        tvdb_id,
        media_type: MediaType::Episode,
        poster_path,
        release_date: details.air_date,
        episode: Some(EpisodeInfo {
            show_tmdb_id,
            season_number: season,
            episode_number: episode,
            still_path,
        }),
    })
}

/// Parse `{external_id}-S{season}E{episode}` for IMDb/TVDB episode lookups.
/// Unlike `parse_episode_id`, the ID portion is returned as a string slice
/// because IMDb IDs like `tt1234567` aren't purely numeric.
fn parse_episode_external<'a>(rest: &'a str, id_value: &str) -> Result<(&'a str, u32, u32), AppError> {
    let upper = rest.to_ascii_uppercase();
    let split_pos = upper.find("-S").ok_or_else(|| {
        AppError::InvalidIdType(format!(
            "episode id must be episode-{{id}}-S{{season}}E{{episode}}: {id_value}"
        ))
    })?;
    let external_id = &rest[..split_pos];
    if external_id.is_empty() {
        return Err(AppError::InvalidIdType(format!(
            "episode id must be episode-{{id}}-S{{season}}E{{episode}}: {id_value}"
        )));
    }
    let se_str = &upper[split_pos + 2..]; // skip "-S"
    let se_parts: Vec<&str> = se_str.splitn(2, 'E').collect();
    if se_parts.len() != 2 {
        return Err(AppError::InvalidIdType(format!(
            "episode id must be episode-{{id}}-S{{season}}E{{episode}}: {id_value}"
        )));
    }
    let season = se_parts[0]
        .parse::<u32>()
        .map_err(|_| AppError::InvalidIdType(id_value.to_string()))?;
    let episode = se_parts[1]
        .parse::<u32>()
        .map_err(|_| AppError::InvalidIdType(id_value.to_string()))?;
    if season > 10_000 || episode > 100_000 {
        return Err(AppError::BadRequest(
            "season must be ≤ 10 000 and episode must be ≤ 100 000".into(),
        ));
    }
    Ok((external_id, season, episode))
}

/// Resolve `episode-{series_imdb_id}-S{season}E{episode}` by first looking up
/// the series via TMDB's Find API, then fetching episode details.
async fn resolve_imdb_episode(
    rest: &str,
    id_value: &str,
    tmdb: &TmdbClient,
    fallback: ImdbFallback<'_>,
) -> Result<ResolvedId, AppError> {
    let (series_imdb_id, season, episode): (&str, u32, u32) =
        parse_episode_external(rest, id_value)?;

    let result: FindResult = tmdb
        .get(
            &format!("/find/{series_imdb_id}"),
            &[("external_source", "imdb_id")],
        )
        .await?;

    let show_tmdb_id = match result.tv_results.first() {
        Some(tv) => tv.id,
        None => resolve_imdb_via_fallback(series_imdb_id, &[MediaType::Tv], tmdb, fallback)
            .await?
            .map(|series| series.tmdb_id)
            .ok_or_else(|| {
                AppError::IdNotFound(format!(
                    "{series_imdb_id} (not found as a TV series on TMDB)"
                ))
            })?,
    };

    resolve_episode_details(tmdb, show_tmdb_id, season, episode, None, None).await
}

/// Resolve `episode-{series_tvdb_id}-S{season}E{episode}` by first looking up
/// the series via TMDB's Find API, then fetching episode details.
async fn resolve_tvdb_episode(
    rest: &str,
    id_value: &str,
    tmdb: &TmdbClient,
) -> Result<ResolvedId, AppError> {
    let (series_tvdb_id, season, episode) = parse_episode_external(rest, id_value)?;

    let result: FindResult = tmdb
        .get(
            &format!("/find/{series_tvdb_id}"),
            &[("external_source", "tvdb_id")],
        )
        .await?;

    let show_tmdb_id = result
        .tv_results
        .first()
        .map(|tv| tv.id)
        .ok_or_else(|| {
            AppError::IdNotFound(format!(
                "{series_tvdb_id} (not found as a TV series on TMDB via TVDB lookup)"
            ))
        })?;

    resolve_episode_details(tmdb, show_tmdb_id, season, episode, None, None).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_imdb() {
        assert_eq!(IdType::parse("imdb").unwrap(), IdType::Imdb);
    }

    #[test]
    fn parse_tmdb() {
        assert_eq!(IdType::parse("tmdb").unwrap(), IdType::Tmdb);
    }

    #[test]
    fn parse_tvdb() {
        assert_eq!(IdType::parse("tvdb").unwrap(), IdType::Tvdb);
    }

    #[test]
    fn parse_invalid_id_type() {
        assert!(IdType::parse("invalid").is_err());
    }

    #[test]
    fn parse_empty_string() {
        assert!(IdType::parse("").is_err());
    }

    #[test]
    fn parse_case_sensitive() {
        // Should not accept uppercase
        assert!(IdType::parse("IMDB").is_err());
        assert!(IdType::parse("Tmdb").is_err());
    }

    #[test]
    fn format_tmdb_id_value_movie() {
        assert_eq!(format_tmdb_id_value(278, &MediaType::Movie, None), "movie-278");
    }

    #[test]
    fn format_tmdb_id_value_tv() {
        assert_eq!(format_tmdb_id_value(1396, &MediaType::Tv, None), "series-1396");
    }

    #[test]
    fn format_tmdb_id_value_episode() {
        let ep = EpisodeInfo {
            show_tmdb_id: 1396,
            season_number: 1,
            episode_number: 1,
            still_path: None,
        };
        assert_eq!(
            format_tmdb_id_value(1396, &MediaType::Episode, Some(&ep)),
            "episode-1396-S1E1"
        );
    }

    #[test]
    fn format_tmdb_id_value_episode_large_numbers() {
        let ep = EpisodeInfo {
            show_tmdb_id: 456,
            season_number: 12,
            episode_number: 24,
            still_path: Some("/still.jpg".into()),
        };
        assert_eq!(
            format_tmdb_id_value(456, &MediaType::Episode, Some(&ep)),
            "episode-456-S12E24"
        );
    }

    #[test]
    fn format_tmdb_id_value_episode_none_falls_back() {
        // Episode with missing EpisodeInfo should not panic, falls back to series format
        assert_eq!(
            format_tmdb_id_value(1396, &MediaType::Episode, None),
            "series-1396"
        );
    }

    // --- parse_episode_id ---

    #[test]
    fn parse_episode_id_valid() {
        let (show, season, ep) = parse_episode_id("1396-S1E1", "episode-1396-S1E1").unwrap();
        assert_eq!(show, 1396);
        assert_eq!(season, 1);
        assert_eq!(ep, 1);
    }

    #[test]
    fn parse_episode_id_multi_digit() {
        let (show, season, ep) = parse_episode_id("456-S12E24", "episode-456-S12E24").unwrap();
        assert_eq!(show, 456);
        assert_eq!(season, 12);
        assert_eq!(ep, 24);
    }

    #[test]
    fn parse_episode_id_missing_season() {
        assert!(parse_episode_id("1396", "episode-1396").is_err());
    }

    #[test]
    fn parse_episode_id_missing_episode() {
        assert!(parse_episode_id("1396-S1", "episode-1396-S1").is_err());
    }

    #[test]
    fn parse_episode_id_non_numeric_show() {
        assert!(parse_episode_id("abc-S1E1", "episode-abc-S1E1").is_err());
    }

    #[test]
    fn parse_episode_id_non_numeric_season() {
        assert!(parse_episode_id("1396-SaE1", "episode-1396-SaE1").is_err());
    }

    #[test]
    fn parse_episode_id_non_numeric_episode() {
        assert!(parse_episode_id("1396-S1Eb", "episode-1396-S1Eb").is_err());
    }

    #[test]
    fn parse_episode_id_lowercase() {
        let (show, season, ep) = parse_episode_id("1396-s1e1", "episode-1396-s1e1").unwrap();
        assert_eq!(show, 1396);
        assert_eq!(season, 1);
        assert_eq!(ep, 1);
    }

    #[test]
    fn parse_episode_id_mixed_case() {
        let (show, season, ep) = parse_episode_id("456-s12E24", "episode-456-s12E24").unwrap();
        assert_eq!(show, 456);
        assert_eq!(season, 12);
        assert_eq!(ep, 24);
    }

    // --- parse_episode_external ---

    #[test]
    fn parse_episode_external_imdb() {
        let (id, season, ep) =
            parse_episode_external("tt14786934-S1E1", "episode-tt14786934-S1E1").unwrap();
        assert_eq!(id, "tt14786934");
        assert_eq!(season, 1);
        assert_eq!(ep, 1);
    }

    #[test]
    fn parse_episode_external_tvdb_numeric() {
        let (id, season, ep) =
            parse_episode_external("81189-S3E5", "episode-81189-S3E5").unwrap();
        assert_eq!(id, "81189");
        assert_eq!(season, 3);
        assert_eq!(ep, 5);
    }

    #[test]
    fn parse_episode_external_lowercase() {
        let (id, season, ep) =
            parse_episode_external("tt14786934-s2e10", "episode-tt14786934-s2e10").unwrap();
        assert_eq!(id, "tt14786934");
        assert_eq!(season, 2);
        assert_eq!(ep, 10);
    }

    #[test]
    fn parse_episode_external_missing_season() {
        assert!(parse_episode_external("tt14786934", "episode-tt14786934").is_err());
    }

    #[test]
    fn parse_episode_external_missing_episode() {
        assert!(parse_episode_external("tt14786934-S1", "episode-tt14786934-S1").is_err());
    }

    #[test]
    fn parse_episode_external_zero_values() {
        let (id, season, ep) =
            parse_episode_external("tt14786934-S0E0", "episode-tt14786934-S0E0").unwrap();
        assert_eq!(id, "tt14786934");
        assert_eq!(season, 0);
        assert_eq!(ep, 0);
    }

    #[test]
    fn parse_episode_external_at_boundary() {
        let (id, season, ep) =
            parse_episode_external("81189-S10000E100000", "episode-81189-S10000E100000").unwrap();
        assert_eq!(id, "81189");
        assert_eq!(season, 10_000);
        assert_eq!(ep, 100_000);
    }

    #[test]
    fn parse_episode_external_over_boundary() {
        assert!(parse_episode_external("81189-S10001E1", "episode-81189-S10001E1").is_err());
        assert!(parse_episode_external("81189-S1E100001", "episode-81189-S1E100001").is_err());
    }

    #[test]
    fn parse_episode_external_empty_id() {
        assert!(parse_episode_external("-S1E1", "episode--S1E1").is_err());
    }

    #[test]
    fn parse_episode_id_rejects_imdb_style_id() {
        assert!(parse_episode_id("tt1234-S1E1", "episode-tt1234-S1E1").is_err());
    }

    // --- bare TVDB id collisions (issue #84) ---
    //
    // TVDB 79168 is both the series Friends (TMDB 1668) and the episode
    // Quantum Leap S4E1 (TMDB show 1592), so TMDB's /find returns both.

    const COLLIDING_FIND: &str = r#"{
        "movie_results": [],
        "tv_results": [{"id": 1668, "poster_path": "/friends.jpg", "first_air_date": "1994-09-22"}],
        "tv_episode_results": [{"show_id": 1592, "season_number": 4, "episode_number": 1, "still_path": "/ql-s4e1.jpg"}]
    }"#;
    const EPISODE_ONLY_FIND: &str = r#"{
        "movie_results": [],
        "tv_results": [],
        "tv_episode_results": [{"show_id": 1592, "season_number": 1, "episode_number": 2, "still_path": "/ql-s1e2.jpg"}]
    }"#;

    fn find(json: &str) -> FindResult {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn pick_tvdb_match_series_preference_prefers_series_over_episode() {
        let r = find(COLLIDING_FIND);
        match pick_tvdb_match(&r, ResolvePreference::Series) {
            Some(TvdbMatch::Tv(tv)) => assert_eq!(tv.id, 1668),
            other => panic!("expected series match, got {other:?}"),
        }
    }

    #[test]
    fn pick_tvdb_match_episode_preference_prefers_episode_over_series() {
        let r = find(COLLIDING_FIND);
        match pick_tvdb_match(&r, ResolvePreference::Episode) {
            Some(TvdbMatch::Episode(ep)) => assert_eq!(ep.show_id, 1592),
            other => panic!("expected episode match, got {other:?}"),
        }
    }

    #[test]
    fn pick_tvdb_match_series_preference_falls_back_to_episode() {
        let r = find(EPISODE_ONLY_FIND);
        assert!(matches!(
            pick_tvdb_match(&r, ResolvePreference::Series),
            Some(TvdbMatch::Episode(_))
        ));
    }

    #[test]
    fn pick_tvdb_match_series_preference_prefers_movie_over_episode() {
        let r = find(r#"{"movie_results": [{"id": 603}], "tv_episode_results": [{"show_id": 1, "season_number": 1, "episode_number": 1}]}"#);
        assert!(matches!(pick_tvdb_match(&r, ResolvePreference::Series), Some(TvdbMatch::Movie(m)) if m.id == 603));
        assert!(matches!(pick_tvdb_match(&r, ResolvePreference::Episode), Some(TvdbMatch::Episode(_))));
    }

    #[test]
    fn pick_tvdb_match_empty() {
        let r = find("{}");
        assert!(pick_tvdb_match(&r, ResolvePreference::Series).is_none());
        assert!(pick_tvdb_match(&r, ResolvePreference::Episode).is_none());
    }

    #[test]
    fn id_cache_key_distinguishes_only_bare_tvdb_episode_preference() {
        use ResolvePreference::{Episode, Series};
        assert_eq!(id_cache_key(IdType::Tvdb, "79168", Series), "tvdb/79168");
        assert_eq!(id_cache_key(IdType::Tvdb, "79168", Episode), "tvdb:episode/79168");
        // Explicit episode form, IMDb and TMDB ids resolve the same either way.
        assert_eq!(id_cache_key(IdType::Tvdb, "episode-79168-S1E1", Episode), "tvdb/episode-79168-S1E1");
        assert_eq!(id_cache_key(IdType::Imdb, "tt0108778", Episode), "imdb/tt0108778");
        assert_eq!(id_cache_key(IdType::Tmdb, "series-1668", Episode), "tmdb/series-1668");
    }

    #[test]
    fn id_cache_keys_covers_every_variant() {
        assert_eq!(id_cache_keys(IdType::Tvdb, "79168"), vec!["tvdb/79168", "tvdb:episode/79168"]);
        assert_eq!(id_cache_keys(IdType::Tvdb, "episode-79168-S1E1"), vec!["tvdb/episode-79168-S1E1"]);
        assert_eq!(id_cache_keys(IdType::Imdb, "tt0108778"), vec!["imdb/tt0108778"]);
    }

    /// Local stand-in for the TMDB API. Returns its client and a counter of
    /// `/find` calls (i.e. resolutions that missed the id cache).
    async fn mock_tmdb() -> (TmdbClient, std::sync::Arc<std::sync::atomic::AtomicU32>) {
        use axum::extract::Path;
        use axum::routing::get;
        use axum::Json;
        use serde_json::{json, Value};
        use std::sync::atomic::{AtomicU32, Ordering};
        use std::sync::Arc;

        let finds = Arc::new(AtomicU32::new(0));
        let finds2 = finds.clone();
        let app = axum::Router::new()
            .route(
                "/find/{id}",
                get(move |Path(id): Path<String>| {
                    let finds = finds2.clone();
                    async move {
                        finds.fetch_add(1, Ordering::SeqCst);
                        let body = match id.as_str() {
                            "79168" => COLLIDING_FIND,
                            "555" => EPISODE_ONLY_FIND,
                            _ => "{}",
                        };
                        Json(serde_json::from_str::<Value>(body).unwrap())
                    }
                }),
            )
            .route(
                "/tv/{id}",
                get(|Path(id): Path<u64>| async move {
                    Json(json!({
                        "poster_path": format!("/tv-{id}.jpg"),
                        "first_air_date": "1994-09-22",
                        "external_ids": {"imdb_id": format!("tt-tv-{id}")}
                    }))
                }),
            )
            .route(
                "/tv/{id}/season/{season}/episode/{episode}",
                get(|Path((id, season, episode)): Path<(u64, u32, u32)>| async move {
                    Json(json!({
                        "still_path": format!("/still-{id}-{season}-{episode}.jpg"),
                        "air_date": "1991-09-18",
                        "external_ids": {"imdb_id": format!("tt-ep-{id}-{season}-{episode}"), "tvdb_id": 79168}
                    }))
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(axum::serve(listener, app).into_future());
        let client = TmdbClient::new("test".into(), reqwest::Client::new())
            .with_api_base(&format!("http://{addr}"));
        (client, finds)
    }

    fn id_cache() -> moka::future::Cache<String, ResolvedId> {
        moka::future::Cache::builder().max_capacity(100).build()
    }

    /// No MDBList configured: the pre-#86 behaviour.
    fn no_fallback() -> ImdbFallback<'static> {
        static MISSES: std::sync::LazyLock<moka::future::Cache<String, ()>> =
            std::sync::LazyLock::new(|| moka::future::Cache::new(100));
        ImdbFallback { mdblist: None, misses: &MISSES }
    }

    fn assert_friends(r: &ResolvedId) {
        assert_eq!(r.media_type, MediaType::Tv);
        assert_eq!(r.tmdb_id, 1668);
        assert_eq!(r.tvdb_id, Some(79168));
        assert!(r.episode.is_none());
    }

    fn assert_quantum_leap_s4e1(r: &ResolvedId) {
        assert_eq!(r.media_type, MediaType::Episode);
        assert_eq!(r.tmdb_id, 1592);
        let ep = r.episode.as_ref().expect("episode info");
        assert_eq!((ep.show_tmdb_id, ep.season_number, ep.episode_number), (1592, 4, 1));
    }

    #[tokio::test]
    async fn resolve_colliding_tvdb_id_by_preference() {
        let (tmdb, _) = mock_tmdb().await;
        let series = resolve(IdType::Tvdb, "79168", ResolvePreference::Series, &tmdb, no_fallback(), &id_cache()).await.unwrap();
        assert_friends(&series);
        let episode = resolve(IdType::Tvdb, "79168", ResolvePreference::Episode, &tmdb, no_fallback(), &id_cache()).await.unwrap();
        assert_quantum_leap_s4e1(&episode);
    }

    #[tokio::test]
    async fn resolve_episode_only_tvdb_id_under_series_preference() {
        let (tmdb, _) = mock_tmdb().await;
        let r = resolve(IdType::Tvdb, "555", ResolvePreference::Series, &tmdb, no_fallback(), &id_cache()).await.unwrap();
        assert_eq!(r.media_type, MediaType::Episode);
        let ep = r.episode.as_ref().unwrap();
        assert_eq!((ep.show_tmdb_id, ep.season_number, ep.episode_number), (1592, 1, 2));
    }

    #[tokio::test]
    async fn resolve_preferences_do_not_share_cache_entries() {
        use std::sync::atomic::Ordering;
        for series_first in [true, false] {
            let (tmdb, finds) = mock_tmdb().await;
            let cache = id_cache();
            let order = if series_first {
                [ResolvePreference::Series, ResolvePreference::Episode]
            } else {
                [ResolvePreference::Episode, ResolvePreference::Series]
            };
            // Twice through: the second pass must be served from cache, and
            // each preference must still get its own answer.
            for _ in 0..2 {
                for pref in order {
                    let r = resolve(IdType::Tvdb, "79168", pref, &tmdb, no_fallback(), &cache).await.unwrap();
                    match pref {
                        ResolvePreference::Series => assert_friends(&r),
                        ResolvePreference::Episode => assert_quantum_leap_s4e1(&r),
                    }
                }
            }
            assert_eq!(finds.load(Ordering::SeqCst), 2, "one /find per preference");
        }
    }

    // --- IMDb ids TMDB's /find can't map (issue #86) ---
    //
    // The mock TMDB's /find knows no IMDb ids; the mock MDBList maps some of
    // them to TMDB ids, and the TMDB details endpoints confirm (or refute) them.

    const MONSTER_IMDB: &str = "tt13207736";
    const MONSTER_TMDB: u64 = 335840;

    struct FallbackMocks {
        tmdb: TmdbClient,
        mdblist: MdblistClient,
        /// `{kind}/{imdb_id}` of every MDBList request, in order.
        mdblist_calls: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    }

    async fn mock_fallback() -> FallbackMocks {
        use axum::extract::Path;
        use axum::http::StatusCode;
        use axum::response::IntoResponse;
        use axum::routing::get;
        use axum::Json;
        use serde_json::json;
        use std::sync::{Arc, Mutex};

        let not_found = || (StatusCode::NOT_FOUND, Json(json!({"status_code": 34}))).into_response();
        let tmdb_app = axum::Router::new()
            .route("/find/{id}", get(|| async { Json(json!({})) }))
            .route(
                "/tv/{id}",
                get(move |Path(id): Path<u64>| async move {
                    match id {
                        // TMDB has the series but no IMDb id for it.
                        MONSTER_TMDB => Json(json!({
                            "poster_path": "/monster.jpg",
                            "first_air_date": "2022-09-21",
                            "external_ids": {"imdb_id": null, "tvdb_id": null}
                        }))
                        .into_response(),
                        // A different series, mapped to a different IMDb id.
                        777 => Json(json!({
                            "poster_path": "/other.jpg",
                            "external_ids": {"imdb_id": "tt0000777"}
                        }))
                        .into_response(),
                        _ => not_found(),
                    }
                }),
            )
            .route(
                "/movie/{id}",
                get(move |Path(id): Path<u64>| async move {
                    match id {
                        603 => Json(json!({"imdb_id": "", "poster_path": "/matrix.jpg", "release_date": "1999-03-30"})).into_response(),
                        _ => not_found(),
                    }
                }),
            )
            .route(
                "/tv/{id}/season/{season}/episode/{episode}",
                get(|Path((id, season, episode)): Path<(u64, u32, u32)>| async move {
                    Json(json!({"still_path": format!("/still-{id}-{season}-{episode}.jpg"), "air_date": "2022-09-21"}))
                }),
            );

        let calls = Arc::new(Mutex::new(Vec::new()));
        let calls2 = calls.clone();
        let mdblist_app = axum::Router::new().route(
            "/imdb/{kind}/{id}",
            get(move |Path((kind, id)): Path<(String, String)>| {
                let calls = calls2.clone();
                async move {
                    calls.lock().unwrap().push(format!("{kind}/{id}"));
                    match (kind.as_str(), id.as_str()) {
                        ("show", MONSTER_IMDB) => Json(json!({
                            "type": "show",
                            "ids": {"imdb": MONSTER_IMDB, "tmdb": MONSTER_TMDB, "tvdb": 389492}
                        }))
                        .into_response(),
                        // MDBList answers with the movie whichever kind is asked.
                        (_, "tt0133093") => Json(json!({"type": "movie", "ids": {"imdb": "tt0133093", "tmdb": 603}})).into_response(),
                        // TMDB maps TMDB 777 to another IMDb id.
                        ("show", "tt1111111") => Json(json!({"type": "show", "ids": {"tmdb": 777}})).into_response(),
                        // TMDB has no such series.
                        ("show", "tt2222222") => Json(json!({"type": "show", "ids": {"tmdb": 999999}})).into_response(),
                        // MDBList fails (here: rejects the key) — transient, not a miss.
                        (_, "tt5000000") => StatusCode::UNAUTHORIZED.into_response(),
                        _ => StatusCode::NOT_FOUND.into_response(),
                    }
                }
            }),
        );

        async fn serve(app: axum::Router) -> String {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            tokio::spawn(axum::serve(listener, app).into_future());
            format!("http://{addr}")
        }
        let http = reqwest::Client::new();
        FallbackMocks {
            tmdb: TmdbClient::new("test".into(), http.clone()).with_api_base(&serve(tmdb_app).await),
            mdblist: MdblistClient::new("test".into(), http).with_api_base(&serve(mdblist_app).await),
            mdblist_calls: calls,
        }
    }

    fn misses() -> moka::future::Cache<String, ()> {
        moka::future::Cache::new(100)
    }

    async fn resolve_imdb_id(
        m: &FallbackMocks,
        fallback: ImdbFallback<'_>,
        imdb_id: &str,
    ) -> Result<ResolvedId, AppError> {
        resolve(IdType::Imdb, imdb_id, ResolvePreference::Series, &m.tmdb, fallback, &id_cache()).await
    }

    fn calls(m: &FallbackMocks) -> Vec<String> {
        m.mdblist_calls.lock().unwrap().clone()
    }

    #[tokio::test]
    async fn imdb_fallback_hit_resolves_series_via_mdblist() {
        let m = mock_fallback().await;
        let misses = misses();
        let fallback = ImdbFallback { mdblist: Some(&m.mdblist), misses: &misses };
        let r = resolve_imdb_id(&m, fallback, MONSTER_IMDB).await.unwrap();
        assert_eq!(r.media_type, MediaType::Tv);
        assert_eq!(r.tmdb_id, MONSTER_TMDB);
        assert_eq!(r.poster_path.as_deref(), Some("/monster.jpg"));
        assert_eq!(r.release_date.as_deref(), Some("2022-09-21"));
        // TMDB has no IMDb/TVDB ids for it; keep the requested IMDb id and
        // MDBList's TVDB id for ratings and cross-id caching.
        assert_eq!(r.imdb_id.as_deref(), Some(MONSTER_IMDB));
        assert_eq!(r.tvdb_id, Some(389492));
        assert_eq!(calls(&m), vec![format!("show/{MONSTER_IMDB}")]);
    }

    #[tokio::test]
    async fn imdb_fallback_hit_is_cached_with_the_id() {
        let m = mock_fallback().await;
        let misses = misses();
        let fallback = ImdbFallback { mdblist: Some(&m.mdblist), misses: &misses };
        let cache = id_cache();
        for _ in 0..2 {
            let r = resolve(IdType::Imdb, MONSTER_IMDB, ResolvePreference::Series, &m.tmdb, fallback, &cache).await.unwrap();
            assert_eq!(r.tmdb_id, MONSTER_TMDB);
        }
        assert_eq!(calls(&m).len(), 1, "second request served from id_cache");
    }

    #[tokio::test]
    async fn imdb_fallback_rejects_other_kind_and_finds_movie() {
        let m = mock_fallback().await;
        let misses = misses();
        let fallback = ImdbFallback { mdblist: Some(&m.mdblist), misses: &misses };
        let r = resolve_imdb_id(&m, fallback, "tt0133093").await.unwrap();
        assert_eq!(r.media_type, MediaType::Movie);
        assert_eq!(r.tmdb_id, 603);
        assert_eq!(r.imdb_id.as_deref(), Some("tt0133093"));
        assert_eq!(calls(&m), vec!["show/tt0133093", "movie/tt0133093"]);
    }

    #[tokio::test]
    async fn imdb_fallback_miss_is_404_and_remembered() {
        let m = mock_fallback().await;
        let misses = misses();
        let fallback = ImdbFallback { mdblist: Some(&m.mdblist), misses: &misses };
        // MDBList doesn't know it; MDBList's TMDB id belongs to another IMDb
        // id; MDBList's TMDB id doesn't exist on TMDB.
        for imdb_id in ["tt0000001", "tt1111111", "tt2222222"] {
            for _ in 0..2 {
                let err = resolve_imdb_id(&m, fallback, imdb_id).await.unwrap_err();
                assert!(matches!(err, AppError::IdNotFound(_)), "{imdb_id}: {err:?}");
            }
            let asked: Vec<_> = calls(&m).into_iter().filter(|c| c.ends_with(imdb_id)).collect();
            assert_eq!(asked, vec![format!("show/{imdb_id}"), format!("movie/{imdb_id}")], "misses are not re-queried");
        }
    }

    #[tokio::test]
    async fn imdb_fallback_failure_is_404_and_not_remembered() {
        let m = mock_fallback().await;
        let misses = misses();
        let fallback = ImdbFallback { mdblist: Some(&m.mdblist), misses: &misses };
        for _ in 0..2 {
            let err = resolve_imdb_id(&m, fallback, "tt5000000").await.unwrap_err();
            assert!(matches!(err, AppError::IdNotFound(_)), "{err:?}");
        }
        assert_eq!(calls(&m).len(), 4, "a failed lookup is retried on the next request");
        assert_eq!(misses.entry_count(), 0);
    }

    #[tokio::test]
    async fn imdb_fallback_unconfigured_keeps_404() {
        let m = mock_fallback().await;
        let err = resolve_imdb_id(&m, no_fallback(), MONSTER_IMDB).await.unwrap_err();
        assert!(matches!(err, AppError::IdNotFound(ref msg) if msg.contains("not found on TMDB")), "{err:?}");
        assert!(calls(&m).is_empty());
    }

    #[tokio::test]
    async fn imdb_fallback_resolves_series_for_episode_id() {
        let m = mock_fallback().await;
        let misses = misses();
        let fallback = ImdbFallback { mdblist: Some(&m.mdblist), misses: &misses };
        let id = format!("episode-{MONSTER_IMDB}-S1E2");
        let r = resolve(IdType::Imdb, &id, ResolvePreference::Episode, &m.tmdb, fallback, &id_cache()).await.unwrap();
        assert_eq!(r.media_type, MediaType::Episode);
        let ep = r.episode.as_ref().unwrap();
        assert_eq!((ep.show_tmdb_id, ep.season_number, ep.episode_number), (MONSTER_TMDB, 1, 2));
        // Only the series kind is asked for an episode's series.
        assert_eq!(calls(&m), vec![format!("show/{MONSTER_IMDB}")]);

        let err = resolve(IdType::Imdb, "episode-tt0133093-S1E1", ResolvePreference::Episode, &m.tmdb, no_fallback(), &id_cache())
            .await
            .unwrap_err();
        assert!(matches!(err, AppError::IdNotFound(_)), "{err:?}");
    }

    #[tokio::test]
    async fn nonexistent_tmdb_id_is_not_found_not_internal_error() {
        use axum::response::IntoResponse;
        let m = mock_fallback().await;
        for id in ["series-999999", "movie-999999"] {
            let err = resolve(IdType::Tmdb, id, ResolvePreference::Series, &m.tmdb, no_fallback(), &id_cache())
                .await
                .unwrap_err();
            assert!(matches!(err, AppError::IdNotFound(_)), "{id}: {err:?}");
            assert_eq!(err.into_response().status(), axum::http::StatusCode::NOT_FOUND, "{id}");
        }
        // A real one with sparse data (no IMDb/TVDB ids) still resolves.
        let r = resolve(IdType::Tmdb, &format!("series-{MONSTER_TMDB}"), ResolvePreference::Series, &m.tmdb, no_fallback(), &id_cache())
            .await
            .unwrap();
        assert_eq!(r.poster_path.as_deref(), Some("/monster.jpg"));
        assert_eq!((r.imdb_id, r.tvdb_id), (None, None));
    }
}

/// The `/find` entry a bare TVDB id resolves to.
#[derive(Debug)]
enum TvdbMatch<'a> {
    Episode(&'a EpisodeFindEntry),
    Tv(&'a FindEntry),
    Movie(&'a FindEntry),
}

/// Pick the match for a bare TVDB id. TVDB episode ids share numbers with
/// series ids, so `/find` can return both; the caller's preference decides.
/// A non-colliding episode id still matches under `Series` (and is then
/// uplifted to its show by the caller).
fn pick_tvdb_match(result: &FindResult, preference: ResolvePreference) -> Option<TvdbMatch<'_>> {
    let episode = result.tv_episode_results.first().map(TvdbMatch::Episode);
    let tv = result.tv_results.first().map(TvdbMatch::Tv);
    let movie = result.movie_results.first().map(TvdbMatch::Movie);
    match preference {
        ResolvePreference::Series => tv.or(movie).or(episode),
        ResolvePreference::Episode => episode.or(tv).or(movie),
    }
}

async fn resolve_tvdb(tvdb_id: &str, preference: ResolvePreference, tmdb: &TmdbClient) -> Result<ResolvedId, AppError> {
    // Handle episode format: episode-{series_tvdb_id}-S{season}E{episode}
    if let Some(rest) = tvdb_id.strip_prefix("episode-") {
        return resolve_tvdb_episode(rest, tvdb_id, tmdb).await;
    }

    let tvdb_id_num = tvdb_id.parse::<u64>().ok();
    let result: FindResult = tmdb
        .get(&format!("/find/{tvdb_id}"), &[("external_source", "tvdb_id")])
        .await?;

    match pick_tvdb_match(&result, preference) {
        Some(TvdbMatch::Episode(ep)) => {
            resolve_episode_details(tmdb, ep.show_id, ep.season_number, ep.episode_number, ep.still_path.clone(), None).await
        }
        Some(TvdbMatch::Tv(tv)) => {
            // We need to fetch details to get the imdb_id
            #[derive(Deserialize)]
            struct TvDetails {
                external_ids: Option<TvExternalIds>,
                poster_path: Option<String>,
                first_air_date: Option<String>,
            }
            #[derive(Deserialize)]
            struct TvExternalIds {
                imdb_id: Option<String>,
            }
            let details: TvDetails = tmdb
                .get(
                    &format!("/tv/{}", tv.id),
                    &[("append_to_response", "external_ids")],
                )
                .await?;
            Ok(ResolvedId {
                imdb_id: details
                    .external_ids
                    .and_then(|e| e.imdb_id)
                    .filter(|s| !s.is_empty()),
                tmdb_id: tv.id,
                tvdb_id: tvdb_id_num,
                media_type: MediaType::Tv,
                poster_path: details.poster_path.or_else(|| tv.poster_path.clone()),
                release_date: details.first_air_date,
                episode: None,
            })
        }
        Some(TvdbMatch::Movie(movie)) => {
            #[derive(Deserialize)]
            struct MovieDetails {
                imdb_id: Option<String>,
                poster_path: Option<String>,
                release_date: Option<String>,
            }
            let details: MovieDetails = tmdb
                .get(&format!("/movie/{}", movie.id), &[])
                .await?;
            Ok(ResolvedId {
                imdb_id: details.imdb_id.filter(|s| !s.is_empty()),
                tmdb_id: movie.id,
                tvdb_id: tvdb_id_num,
                media_type: MediaType::Movie,
                poster_path: details.poster_path.or_else(|| movie.poster_path.clone()),
                release_date: details.release_date,
                episode: None,
            })
        }
        None => Err(AppError::IdNotFound(format!("{tvdb_id} (not found on TMDB via TVDB lookup)"))),
    }
}
