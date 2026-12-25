use std::sync::Arc;

use axum::extract::{Query, State};
use axum::Json;
use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::services::cache_stats::{self, CacheStats};
use crate::services::cdn_stats::CdnReport;
use crate::services::usage::{self, UsageRange, UsageReport};
use crate::AppState;

/// Statistics and how the server keeps images, which decides what they mean.
#[derive(Serialize)]
pub struct WithCacheMode<T> {
    /// Images are only in memory here, and a CDN keeps them.
    pub external_cache_only: bool,
    #[serde(flatten)]
    pub stats: T,
}

/// Statistics about the cached images, kept for [`crate::CACHE_STATS_TTL`].
pub async fn cache_stats(
    State(state): State<Arc<AppState>>,
) -> Result<Json<WithCacheMode<Arc<CacheStats>>>, AppError> {
    let external_cache_only = state.config.external_cache_only;
    // In its own task, so that the work isn't lost when the client disconnects.
    // Requests that come meanwhile wait for the same result.
    let task = tokio::spawn(async move {
        let compute = async { cache_stats::compute(&state.db, chrono::Utc::now().timestamp()).await.map(Arc::new) };
        state.cache_stats.try_get_with((), compute).await
    });
    let stats = task.await.map_err(|e| AppError::Other(e.to_string()))?;
    let stats = stats.map_err(AppError::from_cached)?;
    Ok(Json(WithCacheMode { external_cache_only, stats }))
}

#[derive(Deserialize)]
pub struct UsageQuery {
    pub range: Option<String>,
}

impl UsageQuery {
    fn range(&self) -> Result<UsageRange, AppError> {
        self.range.as_deref().map_or(Ok(UsageRange::Week), UsageRange::parse)
    }
}

#[derive(Serialize)]
pub struct UsageStats {
    /// Whether there are statistics of the CDN too, see [`cdn_stats`].
    pub cdn_stats: bool,
    #[serde(flatten)]
    pub report: UsageReport,
}

/// Requests, renders and upstream calls as saved by the last flush.
pub async fn usage_stats(
    State(state): State<Arc<AppState>>,
    Query(query): Query<UsageQuery>,
) -> Result<Json<WithCacheMode<UsageStats>>, AppError> {
    let report = usage::report(&state.db, query.range()?, chrono::Utc::now().timestamp()).await?;
    let stats = UsageStats { cdn_stats: state.cdn_stats.is_some(), report };
    Ok(Json(WithCacheMode { external_cache_only: state.config.external_cache_only, stats }))
}

#[derive(Serialize)]
pub struct CdnStatsResponse {
    pub configured: bool,
    /// Left out if not configured.
    #[serde(flatten)]
    pub report: Option<CdnReport>,
}

/// Requests that the CDN counted, as last fetched. Doesn't contact Cloudflare.
pub async fn cdn_stats(
    State(state): State<Arc<AppState>>,
    Query(query): Query<UsageQuery>,
) -> Result<Json<CdnStatsResponse>, AppError> {
    let range = query.range()?;
    let report = match &state.cdn_stats {
        Some(cdn) => Some(cdn.report(&state.db, range, chrono::Utc::now().timestamp()).await?),
        None => None,
    };
    Ok(Json(CdnStatsResponse { configured: report.is_some(), report }))
}
