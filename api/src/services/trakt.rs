use std::sync::Arc;

use crate::error::AppError;
use crate::services::retry::{self, Cooldown, TRAKT_RETRY};
use crate::services::usage::CountedClient;
use serde::Deserialize;
use zeroize::Zeroizing;

#[derive(Clone)]
pub struct TraktClient {
    client_id: Arc<Zeroizing<String>>,
    http: CountedClient,
    /// Trakt's limit is per client ID and address, so a 429 pauses every lookup.
    cooldown: Cooldown,
    /// API root; only overridden in tests to point at a mock server.
    api_base: Arc<str>,
}

const TRAKT_API_BASE: &str = "https://api.trakt.tv";

#[derive(Debug, Deserialize)]
pub struct TraktRatingsResponse {
    pub rating: f64,
    pub votes: u64,
}

impl TraktClient {
    pub fn new(client_id: String, http: impl Into<CountedClient>) -> Self {
        Self {
            client_id: Arc::new(Zeroizing::new(client_id)),
            http: http.into(),
            cooldown: Cooldown::default(),
            api_base: TRAKT_API_BASE.into(),
        }
    }

    /// Point API calls at a different root, e.g. a local mock server.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_api_base(mut self, api_base: &str) -> Self {
        self.api_base = api_base.into();
        self
    }

    /// Build a GET request with the required Trakt API headers.
    ///
    /// Trakt's API requires `Content-Type: application/json` even on GET
    /// requests (no body). This is a quirk of their API spec.
    fn request(&self, url: &str) -> reqwest::RequestBuilder {
        self.http
            .get(url)
            .header("Content-Type", "application/json")
            .header("trakt-api-version", "2")
            .header("trakt-api-key", self.client_id.as_str())
    }

    /// Fetch a ratings endpoint. Returns `Ok(None)` when Trakt responds 404
    /// (the title/episode simply isn't catalogued), which is an expected,
    /// non-error outcome — only genuine failures surface as `Err`. While Trakt wants
    /// to be left alone, this waits if that ends within two seconds, and otherwise
    /// returns `RateLimited` without asking Trakt.
    async fn get_rating(&self, path: &str) -> Result<Option<TraktRatingsResponse>, AppError> {
        let url = format!("{}{path}", self.api_base);
        let resp = retry::send_with_cooldown(&self.http.usage, &TRAKT_RETRY, &self.cooldown, || {
            self.request(&url).send()
        })
        .await?;
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let resp = resp.error_for_status()?;
        Ok(Some(retry::read_json(&self.http.usage, &TRAKT_RETRY, resp).await?))
    }

    pub async fn get_movie_rating(
        &self,
        imdb_id: &str,
    ) -> Result<Option<TraktRatingsResponse>, AppError> {
        self.get_rating(&format!("/movies/{imdb_id}/ratings"))
            .await
    }

    pub async fn get_show_rating(
        &self,
        imdb_id: &str,
    ) -> Result<Option<TraktRatingsResponse>, AppError> {
        self.get_rating(&format!("/shows/{imdb_id}/ratings"))
            .await
    }

    pub async fn get_episode_rating(
        &self,
        show_id: &str,
        season: u32,
        episode: u32,
    ) -> Result<Option<TraktRatingsResponse>, AppError> {
        self.get_rating(&format!(
            "/shows/{show_id}/seasons/{season}/episodes/{episode}/ratings"
        ))
        .await
    }
}
