use std::sync::Arc;

use axum::extract::{Query, State};
use axum::Json;
use serde::Deserialize;

use crate::error::AppError;
use crate::services::cache_stats::{self, CacheStats};
use crate::services::usage::{self, UsageRange, UsageReport};
use crate::AppState;

/// Statistics about the cached images, kept for [`crate::CACHE_STATS_TTL`].
pub async fn cache_stats(State(state): State<Arc<AppState>>) -> Result<Json<Arc<CacheStats>>, AppError> {
    // In its own task, so that the work isn't lost when the client disconnects.
    // Requests that come meanwhile wait for the same result.
    let task = tokio::spawn(async move {
        let compute = async { cache_stats::compute(&state.db, chrono::Utc::now().timestamp()).await.map(Arc::new) };
        state.cache_stats.try_get_with((), compute).await
    });
    let stats = task.await.map_err(|e| AppError::Other(e.to_string()))?;
    stats.map(Json).map_err(AppError::from_cached)
}

#[derive(Deserialize)]
pub struct UsageQuery {
    pub range: Option<String>,
}

/// Requests, renders and upstream calls as saved by the last flush.
pub async fn usage_stats(
    State(state): State<Arc<AppState>>,
    Query(query): Query<UsageQuery>,
) -> Result<Json<UsageReport>, AppError> {
    let range = query.range.as_deref().map_or(Ok(UsageRange::Week), UsageRange::parse)?;
    Ok(Json(usage::report(&state.db, range, chrono::Utc::now().timestamp()).await?))
}
