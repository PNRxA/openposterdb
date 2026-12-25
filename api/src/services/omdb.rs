use std::sync::Arc;

use crate::error::AppError;
use crate::services::retry::{self, OMDB_RETRY};
use crate::services::usage::CountedClient;
use serde::Deserialize;
use zeroize::Zeroizing;

#[derive(Clone)]
pub struct OmdbClient {
    api_key: Arc<Zeroizing<String>>,
    http: CountedClient,
}

#[derive(Debug, Deserialize)]
pub struct OmdbResponse {
    #[serde(rename = "Ratings", default)]
    pub ratings: Vec<OmdbRating>,
    #[serde(rename = "imdbRating")]
    pub imdb_rating: Option<String>,
    #[serde(rename = "Metascore")]
    pub metascore: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct OmdbRating {
    #[serde(rename = "Source")]
    pub source: String,
    #[serde(rename = "Value")]
    pub value: String,
}

impl OmdbClient {
    pub fn new(api_key: String, http: impl Into<CountedClient>) -> Self {
        Self { api_key: Arc::new(Zeroizing::new(api_key)), http: http.into() }
    }

    pub async fn get_ratings(&self, imdb_id: &str) -> Result<OmdbResponse, AppError> {
        let imdb_id = imdb_id.to_owned();
        let resp = retry::send_with_retry(&self.http.usage, &OMDB_RETRY, || {
            self.http
                .get("https://www.omdbapi.com/")
                .query(&[("apikey", self.api_key.as_str()), ("i", imdb_id.as_str())])
                .send()
        })
        .await?
        .error_for_status()?;
        retry::read_json(&self.http.usage, &OMDB_RETRY, resp).await
    }
}
