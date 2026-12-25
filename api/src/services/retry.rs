use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use rand::Rng;
use reqwest::{Response, StatusCode};
use serde::de::DeserializeOwned;
use tokio::time::Instant;

use crate::error::AppError;
use crate::services::usage::Usage;

pub struct RetryConfig {
    pub max_retries: u32,
    pub base_delay: Duration,
    pub max_delay: Duration,
    pub service_name: &'static str,
}

pub const TMDB_API_RETRY: RetryConfig = RetryConfig {
    max_retries: 2,
    base_delay: Duration::from_millis(500),
    max_delay: Duration::from_secs(4),
    service_name: "tmdb",
};

pub const TMDB_CDN_RETRY: RetryConfig = RetryConfig {
    max_retries: 2,
    base_delay: Duration::from_secs(1),
    max_delay: Duration::from_secs(8),
    service_name: "tmdb-cdn",
};

pub const FANART_RETRY: RetryConfig = RetryConfig {
    max_retries: 3,
    base_delay: Duration::from_secs(1),
    max_delay: Duration::from_secs(8),
    service_name: "fanart",
};

pub const OMDB_RETRY: RetryConfig = RetryConfig {
    max_retries: 1,
    base_delay: Duration::from_secs(2),
    max_delay: Duration::from_secs(2),
    service_name: "omdb",
};

pub const MDBLIST_RETRY: RetryConfig = RetryConfig {
    max_retries: 1,
    base_delay: Duration::from_secs(2),
    max_delay: Duration::from_secs(2),
    service_name: "mdblist",
};

pub const TRAKT_RETRY: RetryConfig = RetryConfig {
    max_retries: 1,
    base_delay: Duration::from_secs(2),
    max_delay: Duration::from_secs(2),
    service_name: "trakt",
};

/// Whether a status means that the service is failing or refusing for now.
pub(crate) fn is_transient(status: StatusCode) -> bool {
    status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error()
}

/// How long to leave a service alone if it keeps answering 429 without saying when
/// to come back.
const DEFAULT_PAUSE: Duration = Duration::from_secs(60);

/// Longest pause a service can ask for, so that no value overflows an `Instant`.
const MAX_PAUSE_SECS: u64 = 365 * 86_400;

/// A pause of all requests to a service after a 429, shared by all clones.
#[derive(Clone, Default)]
pub struct Cooldown {
    until: Arc<Mutex<Option<Instant>>>,
}

impl Cooldown {
    /// When the pause ends, if there is one now.
    fn until(&self) -> Option<Instant> {
        let until = *self.until.lock().unwrap_or_else(PoisonError::into_inner);
        until.filter(|&until| until > Instant::now())
    }

    /// Pause for at least this long. Never shortens a pause. Returns whether there
    /// was none before.
    fn start(&self, pause: Duration) -> bool {
        let now = Instant::now();
        let mut until = self.until.lock().unwrap_or_else(PoisonError::into_inner);
        let is_new = until.is_none_or(|until| until <= now);
        *until = (*until).max(Some(now + pause));
        is_new
    }

    /// Wait until the pause is over. Returns `false` without waiting for the rest of
    /// it if that would take longer than `max_wait` in total.
    async fn wait(&self, max_wait: Duration) -> bool {
        let give_up = Instant::now() + max_wait;
        // Another 429 may extend the pause in the meantime.
        while let Some(until) = self.until() {
            if until > give_up {
                return false;
            }
            tokio::time::sleep(add_jitter(until - Instant::now())).await;
        }
        true
    }
}

/// Send an HTTP request with retry logic for transient failures.
///
/// The closure must rebuild and send the request each time (since `RequestBuilder`
/// is not `Clone`). Returns the raw `Response` so callers keep their existing
/// status-handling logic. Every attempt is counted in `usage`, and as an error if it
/// got no response, a transient failure, or a 401 or 403: these APIs answer so when
/// they reject the key or its quota is used up. Read the body with [`read_json`].
pub async fn send_with_retry<F, Fut>(usage: &Usage, config: &RetryConfig, request_fn: F) -> Result<Response, AppError>
where
    F: Fn() -> Fut,
    Fut: Future<Output = Result<Response, reqwest::Error>>,
{
    send(usage, config, None, request_fn).await
}

/// [`send_with_retry`] for a service whose 429 applies to all requests: it starts a
/// pause of as long as `Retry-After` says. Before every attempt, a request waits for
/// the pause to end if that takes no longer than the config's `max_delay`. Otherwise
/// it isn't sent, and the result is [`AppError::RateLimited`], as it is if the last
/// attempt is answered 429. Attempts that aren't sent aren't counted.
pub async fn send_with_cooldown<F, Fut>(
    usage: &Usage,
    config: &RetryConfig,
    cooldown: &Cooldown,
    request_fn: F,
) -> Result<Response, AppError>
where
    F: Fn() -> Fut,
    Fut: Future<Output = Result<Response, reqwest::Error>>,
{
    send(usage, config, Some(cooldown), request_fn).await
}

async fn send<F, Fut>(
    usage: &Usage,
    config: &RetryConfig,
    cooldown: Option<&Cooldown>,
    request_fn: F,
) -> Result<Response, AppError>
where
    F: Fn() -> Fut,
    Fut: Future<Output = Result<Response, reqwest::Error>>,
{
    for attempt in 0..=config.max_retries {
        // Wait for a pause started by this request's last attempt or by another request.
        if let Some(cooldown) = cooldown
            && !cooldown.wait(config.max_delay).await
        {
            return Err(AppError::RateLimited(config.service_name));
        }
        usage.upstream_call(config.service_name);
        let result = request_fn().await;
        let is_error = result.as_ref().map_or(true, |resp| {
            is_transient(resp.status()) || matches!(resp.status(), StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN)
        });
        if is_error {
            usage.upstream_error(config.service_name);
        }

        match result {
            Ok(resp) => {
                let status = resp.status();

                if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                    if let Some(cooldown) = cooldown {
                        let is_last = attempt == config.max_retries;
                        // Without a usable `Retry-After`, back off and retry first.
                        if let Some(pause) = retry_after(&resp).or(is_last.then_some(DEFAULT_PAUSE)) {
                            if cooldown.start(pause) {
                                tracing::warn!(
                                    service = config.service_name,
                                    retry_after = ?resp.headers().get(reqwest::header::RETRY_AFTER),
                                    x_ratelimit = ?resp.headers().get("x-ratelimit"),
                                    "{status}, pausing all requests for {}s",
                                    pause.as_secs(),
                                );
                            }
                            if is_last {
                                return Err(AppError::RateLimited(config.service_name));
                            }
                            continue;
                        }
                    }

                    if attempt == config.max_retries {
                        tracing::warn!(
                            service = config.service_name,
                            "request failed after {} retries: 429 Too Many Requests",
                            config.max_retries,
                        );
                        return Ok(resp);
                    }

                    let delay = retry_after_delay(&resp, config, attempt);
                    tracing::warn!(
                        service = config.service_name,
                        "429 Too Many Requests, retrying (attempt {}/{}, delay {}ms)",
                        attempt + 1,
                        config.max_retries,
                        delay.as_millis(),
                    );
                    tokio::time::sleep(delay).await;
                    continue;
                }

                if status.is_server_error() {
                    if attempt == config.max_retries {
                        tracing::warn!(
                            service = config.service_name,
                            "request failed after {} retries: {status}",
                            config.max_retries,
                        );
                        return Ok(resp);
                    }

                    let delay = backoff_delay(config, attempt);
                    tracing::warn!(
                        service = config.service_name,
                        "{status}, retrying (attempt {}/{}, delay {}ms)",
                        attempt + 1,
                        config.max_retries,
                        delay.as_millis(),
                    );
                    tokio::time::sleep(delay).await;
                    continue;
                }

                // 2xx, 3xx, or non-retryable 4xx — return immediately
                return Ok(resp);
            }
            Err(e) => {
                // Strip the API key from the request URL before it reaches the
                // logs or the wrapped error (reqwest embeds the full URL, query
                // string included, in its Display). See `error::redact_url_secrets`.
                let e = crate::error::redact_url_secrets(e);
                if attempt == config.max_retries {
                    tracing::warn!(
                        service = config.service_name,
                        "request failed after {} retries: {e}",
                        config.max_retries,
                    );
                    return Err(AppError::Api(e));
                }

                let delay = backoff_delay(config, attempt);
                tracing::warn!(
                    service = config.service_name,
                    "connection error, retrying (attempt {}/{}, delay {}ms): {e}",
                    attempt + 1,
                    config.max_retries,
                    delay.as_millis(),
                );
                tokio::time::sleep(delay).await;
            }
        }
    }

    // All paths return inside the loop; this is unreachable but satisfies the compiler.
    unreachable!("retry loop always returns within max_retries iterations")
}

/// Read the JSON body of a successful response from [`send_with_retry`]. If it is cut
/// off or can't be parsed, the attempt counts as an error after all.
pub async fn read_json<T: DeserializeOwned>(usage: &Usage, config: &RetryConfig, resp: Response) -> Result<T, AppError> {
    let result = resp.json().await;
    if result.is_err() {
        usage.upstream_error(config.service_name);
    }
    Ok(result?)
}

/// The `Retry-After` header, if it is a number of seconds.
fn retry_after_secs(resp: &Response) -> Option<u64> {
    resp.headers().get(reqwest::header::RETRY_AFTER)?.to_str().ok()?.trim().parse().ok()
}

/// How long `Retry-After` asks to wait, in seconds or as a date. `None` if that is
/// no time at all.
fn retry_after(resp: &Response) -> Option<Duration> {
    let secs = retry_after_secs(resp).or_else(|| {
        let date = resp.headers().get(reqwest::header::RETRY_AFTER)?.to_str().ok()?;
        let date = chrono::DateTime::parse_from_rfc2822(date.trim()).ok()?;
        u64::try_from(date.timestamp() - chrono::Utc::now().timestamp()).ok()
    })?;
    (secs > 0).then(|| Duration::from_secs(secs.min(MAX_PAUSE_SECS)))
}

/// Parse `Retry-After` header as seconds, falling back to exponential backoff.
pub(crate) fn retry_after_delay(resp: &Response, config: &RetryConfig, attempt: u32) -> Duration {
    match retry_after_secs(resp) {
        Some(secs) => add_jitter(Duration::from_secs(secs).min(config.max_delay)),
        None => backoff_delay(config, attempt),
    }
}

/// Exponential backoff: `min(base_delay * 2^attempt, max_delay)` + jitter.
pub(crate) fn backoff_delay(config: &RetryConfig, attempt: u32) -> Duration {
    let delay = config
        .base_delay
        .saturating_mul(1 << attempt)
        .min(config.max_delay);
    add_jitter(delay)
}

/// Add small random jitter (0–25% of delay).
fn add_jitter(delay: Duration) -> Duration {
    let jitter_ms = rand::rng().random_range(0..=delay.as_millis() as u64 / 4);
    delay + Duration::from_millis(jitter_ms)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;

    use axum::response::IntoResponse;

    /// Tiny test server that returns a sequence of status codes, then 200.
    /// Returns the server URL and a request counter.
    async fn mock_server(statuses: Vec<u16>) -> (String, Arc<AtomicU32>) {
        let counter = Arc::new(AtomicU32::new(0));
        let counter_clone = counter.clone();
        let statuses = Arc::new(statuses);

        let app = axum::Router::new().route(
            "/",
            axum::routing::get(move || {
                let counter = counter_clone.clone();
                let statuses = statuses.clone();
                async move {
                    let n = counter.fetch_add(1, Ordering::SeqCst) as usize;
                    let code = statuses.get(n).copied().unwrap_or(200);
                    axum::http::StatusCode::from_u16(code).unwrap_or(axum::http::StatusCode::OK)
                }
            }),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(axum::serve(listener, app).into_future());
        (format!("http://{addr}"), counter)
    }

    /// Server that returns a specific header along with the status code sequence.
    async fn mock_server_with_headers(
        statuses: Vec<(u16, Vec<(&'static str, &'static str)>)>,
    ) -> (String, Arc<AtomicU32>) {
        let counter = Arc::new(AtomicU32::new(0));
        let counter_clone = counter.clone();
        let statuses: Arc<Vec<(u16, Vec<(&'static str, &'static str)>)>> = Arc::new(statuses);

        let app = axum::Router::new().route(
            "/",
            axum::routing::get(move || {
                let counter = counter_clone.clone();
                let statuses = statuses.clone();
                async move {
                    let n = counter.fetch_add(1, Ordering::SeqCst) as usize;
                    let (code, headers) = statuses
                        .get(n)
                        .cloned()
                        .unwrap_or((200, vec![]));
                    let status = axum::http::StatusCode::from_u16(code)
                        .unwrap_or(axum::http::StatusCode::OK);
                    let mut resp = status.into_response();
                    for (k, v) in headers {
                        resp.headers_mut().insert(
                            axum::http::HeaderName::from_static(k),
                            axum::http::HeaderValue::from_static(v),
                        );
                    }
                    resp
                }
            }),
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(axum::serve(listener, app).into_future());
        (format!("http://{addr}"), counter)
    }

    const FAST: RetryConfig = RetryConfig {
        max_retries: 2,
        base_delay: Duration::from_millis(1),
        max_delay: Duration::from_millis(10),
        service_name: "test",
    };

    #[test]
    fn backoff_respects_max_delay() {
        let config = RetryConfig {
            max_retries: 5,
            base_delay: Duration::from_secs(1),
            max_delay: Duration::from_secs(4),
            service_name: "test",
        };
        let delay = backoff_delay(&config, 3);
        assert!(delay <= Duration::from_secs(5));
        assert!(delay >= Duration::from_secs(4));
    }

    #[test]
    fn backoff_first_attempt() {
        let config = RetryConfig {
            max_retries: 2,
            base_delay: Duration::from_millis(500),
            max_delay: Duration::from_secs(4),
            service_name: "test",
        };
        let delay = backoff_delay(&config, 0);
        assert!(delay >= Duration::from_millis(500));
        assert!(delay <= Duration::from_millis(625));
    }

    #[tokio::test]
    async fn success_on_first_try() {
        let (url, counter) = mock_server(vec![200]).await;
        let client = reqwest::Client::new();
        let resp = send_with_retry(&Usage::default(), &FAST, || client.get(&url).send()).await.unwrap();
        assert_eq!(resp.status(), 200);
        assert_eq!(counter.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn retry_429_then_success() {
        let (url, counter) = mock_server(vec![429, 200]).await;
        let client = reqwest::Client::new();
        let resp = send_with_retry(&Usage::default(), &FAST, || client.get(&url).send()).await.unwrap();
        assert_eq!(resp.status(), 200);
        assert_eq!(counter.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn retry_429_exhausted_returns_429() {
        let (url, counter) = mock_server(vec![429, 429, 429]).await;
        let client = reqwest::Client::new();
        let resp = send_with_retry(&Usage::default(), &FAST, || client.get(&url).send()).await.unwrap();
        assert_eq!(resp.status(), 429);
        assert_eq!(counter.load(Ordering::SeqCst), 3); // initial + 2 retries
    }

    #[tokio::test]
    async fn retry_500_then_success() {
        let (url, counter) = mock_server(vec![500, 200]).await;
        let client = reqwest::Client::new();
        let resp = send_with_retry(&Usage::default(), &FAST, || client.get(&url).send()).await.unwrap();
        assert_eq!(resp.status(), 200);
        assert_eq!(counter.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn retry_502_then_success() {
        let (url, counter) = mock_server(vec![502, 200]).await;
        let client = reqwest::Client::new();
        let resp = send_with_retry(&Usage::default(), &FAST, || client.get(&url).send()).await.unwrap();
        assert_eq!(resp.status(), 200);
        assert_eq!(counter.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn retry_503_then_success() {
        let (url, counter) = mock_server(vec![503, 200]).await;
        let client = reqwest::Client::new();
        let resp = send_with_retry(&Usage::default(), &FAST, || client.get(&url).send()).await.unwrap();
        assert_eq!(resp.status(), 200);
        assert_eq!(counter.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn no_retry_on_404() {
        let (url, counter) = mock_server(vec![404]).await;
        let client = reqwest::Client::new();
        let resp = send_with_retry(&Usage::default(), &FAST, || client.get(&url).send()).await.unwrap();
        assert_eq!(resp.status(), 404);
        assert_eq!(counter.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn no_retry_on_401() {
        let (url, counter) = mock_server(vec![401]).await;
        let client = reqwest::Client::new();
        let resp = send_with_retry(&Usage::default(), &FAST, || client.get(&url).send()).await.unwrap();
        assert_eq!(resp.status(), 401);
        assert_eq!(counter.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn no_retry_on_403() {
        let (url, counter) = mock_server(vec![403]).await;
        let client = reqwest::Client::new();
        let resp = send_with_retry(&Usage::default(), &FAST, || client.get(&url).send()).await.unwrap();
        assert_eq!(resp.status(), 403);
        assert_eq!(counter.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn no_retry_on_400() {
        let (url, counter) = mock_server(vec![400]).await;
        let client = reqwest::Client::new();
        let resp = send_with_retry(&Usage::default(), &FAST, || client.get(&url).send()).await.unwrap();
        assert_eq!(resp.status(), 400);
        assert_eq!(counter.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn connection_error_retries() {
        // Point at a port nothing is listening on
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_millis(50))
            .build()
            .unwrap();
        let config = RetryConfig {
            max_retries: 1,
            base_delay: Duration::from_millis(1),
            max_delay: Duration::from_millis(10),
            service_name: "test",
        };
        let result =
            send_with_retry(&Usage::default(), &config, || client.get("http://127.0.0.1:1").send()).await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn retry_after_header_respected() {
        let (url, counter) = mock_server_with_headers(vec![
            (429, vec![("retry-after", "1")]),
            (200, vec![]),
        ])
        .await;
        let client = reqwest::Client::new();
        let config = RetryConfig {
            max_retries: 1,
            base_delay: Duration::from_millis(1),
            max_delay: Duration::from_secs(5),
            service_name: "test",
        };
        let start = tokio::time::Instant::now();
        let resp = send_with_retry(&Usage::default(), &config, || client.get(&url).send()).await.unwrap();
        let elapsed = start.elapsed();
        assert_eq!(resp.status(), 200);
        assert_eq!(counter.load(Ordering::SeqCst), 2);
        // Should have waited ~1s (the Retry-After value), not the 1ms base_delay
        assert!(elapsed >= Duration::from_millis(900));
    }

    #[tokio::test]
    async fn retry_after_capped_to_max_delay() {
        let (url, counter) = mock_server_with_headers(vec![
            (429, vec![("retry-after", "60")]),
            (200, vec![]),
        ])
        .await;
        let client = reqwest::Client::new();
        let config = RetryConfig {
            max_retries: 1,
            base_delay: Duration::from_millis(1),
            max_delay: Duration::from_millis(50),
            service_name: "test",
        };
        let start = tokio::time::Instant::now();
        let resp = send_with_retry(&Usage::default(), &config, || client.get(&url).send()).await.unwrap();
        let elapsed = start.elapsed();
        assert_eq!(resp.status(), 200);
        assert_eq!(counter.load(Ordering::SeqCst), 2);
        // 60s Retry-After capped to 50ms max_delay + up to 25% jitter
        assert!(elapsed < Duration::from_millis(200));
    }

    #[tokio::test]
    async fn mixed_5xx_then_429_then_success() {
        let (url, counter) = mock_server(vec![503, 429, 200]).await;
        let client = reqwest::Client::new();
        let resp = send_with_retry(&Usage::default(), &FAST, || client.get(&url).send()).await.unwrap();
        assert_eq!(resp.status(), 200);
        assert_eq!(counter.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn server_error_exhausted_returns_last_status() {
        let (url, counter) = mock_server(vec![503, 502, 500]).await;
        let client = reqwest::Client::new();
        let resp = send_with_retry(&Usage::default(), &FAST, || client.get(&url).send()).await.unwrap();
        assert_eq!(resp.status(), 500);
        assert_eq!(counter.load(Ordering::SeqCst), 3);
    }

    // --- Cooldown ---

    /// Like Trakt's: one retry, for which it may wait two seconds.
    const PAUSING: RetryConfig = RetryConfig {
        max_retries: 1,
        base_delay: Duration::from_millis(1),
        max_delay: Duration::from_secs(2),
        service_name: "test",
    };

    async fn send_to(url: &str, cooldown: &Cooldown) -> Result<StatusCode, AppError> {
        let client = reqwest::Client::new();
        let resp = send_with_cooldown(&Usage::default(), &PAUSING, cooldown, || client.get(url).send()).await?;
        Ok(resp.status())
    }

    fn assert_paused(result: Result<StatusCode, AppError>) {
        assert!(matches!(result, Err(AppError::RateLimited("test"))), "{result:?}");
    }

    /// Seconds left of the pause, rounded up.
    fn secs_left(cooldown: &Cooldown) -> u64 {
        cooldown.until().map_or(0, |until| (until - Instant::now()).as_secs() + 1)
    }

    #[tokio::test]
    async fn long_retry_after_pauses_without_a_retry() {
        let (url, counter) = mock_server_with_headers(vec![(429, vec![("retry-after", "300")])]).await;
        let cooldown = Cooldown::default();
        assert_paused(send_to(&url, &cooldown).await);
        // A zero timeout only passes if the result is there without any waiting.
        let second = tokio::time::timeout(Duration::ZERO, send_to(&url, &cooldown.clone())).await;
        assert_paused(second.expect("should fail at once"));
        assert_eq!(counter.load(Ordering::SeqCst), 1);
        assert_eq!(secs_left(&cooldown), 300);
    }

    #[tokio::test]
    async fn requests_resume_after_the_pause() {
        let (url, counter) = mock_server(vec![200]).await;
        let cooldown = Cooldown::default();
        let start = Instant::now();
        assert!(cooldown.start(Duration::from_millis(200)));
        assert_eq!(send_to(&url, &cooldown).await.unwrap(), 200);
        assert!(start.elapsed() >= Duration::from_millis(200));
        assert_eq!(counter.load(Ordering::SeqCst), 1);
        assert!(cooldown.start(Duration::from_millis(1)), "a new pause");
    }

    #[tokio::test]
    async fn request_started_during_a_short_pause_waits_for_its_end() {
        let (url, counter) = mock_server_with_headers(vec![(429, vec![("retry-after", "1")])]).await;
        let cooldown = Cooldown::default();
        let second = async {
            // Not `until()`, which would miss a pause that is already over.
            while cooldown.until.lock().unwrap().is_none() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            send_to(&url, &cooldown).await
        };
        let (first, second) = tokio::join!(send_to(&url, &cooldown), second);
        assert_eq!(first.unwrap(), 200);
        assert_eq!(second.unwrap(), 200);
        assert_eq!(counter.load(Ordering::SeqCst), 3, "one 429, then one success each");
    }

    #[tokio::test]
    async fn short_retry_after_is_waited_for_once() {
        let short = || (429, vec![("retry-after", "1")]);
        let (url, counter) = mock_server_with_headers(vec![short(), (200, vec![]), short(), short()]).await;
        let cooldown = Cooldown::default();
        let start = Instant::now();
        assert_eq!(send_to(&url, &cooldown).await.unwrap(), 200);
        assert!(start.elapsed() >= Duration::from_secs(1));
        assert_eq!(counter.load(Ordering::SeqCst), 2);

        assert_paused(send_to(&url, &cooldown).await);
        assert_eq!(counter.load(Ordering::SeqCst), 4);
        assert_eq!(secs_left(&cooldown), 1);
    }

    #[tokio::test]
    async fn unusable_retry_after_backs_off_then_pauses() {
        for header in [None, Some("soon"), Some("0"), Some("Sun, 06 Nov 1994 08:49:37 GMT")] {
            let headers = || header.map(|value| ("retry-after", value)).into_iter().collect::<Vec<_>>();
            let (url, counter) = mock_server_with_headers(vec![
                (429, headers()),
                (200, vec![]),
                (429, headers()),
                (429, headers()),
            ])
            .await;
            let cooldown = Cooldown::default();
            assert_eq!(send_to(&url, &cooldown).await.unwrap(), 200, "{header:?}");
            assert_eq!(secs_left(&cooldown), 0, "{header:?}");
            assert_paused(send_to(&url, &cooldown).await);
            assert_paused(send_to(&url, &cooldown).await);
            assert_eq!(counter.load(Ordering::SeqCst), 4, "{header:?}");
            assert_eq!(secs_left(&cooldown), DEFAULT_PAUSE.as_secs(), "{header:?}");
        }
    }

    #[tokio::test]
    async fn retry_after_may_be_a_date_or_huge() {
        let date = (chrono::Utc::now() + chrono::Duration::seconds(300)).to_rfc2822();
        let year = MAX_PAUSE_SECS;
        for (header, expected) in [(date.leak() as &'static str, 290..=300), ("18446744073709551615", year..=year)] {
            let (url, counter) = mock_server_with_headers(vec![(429, vec![("retry-after", header)])]).await;
            let cooldown = Cooldown::default();
            assert_paused(send_to(&url, &cooldown).await);
            assert_eq!(counter.load(Ordering::SeqCst), 1, "{header}");
            assert!(expected.contains(&secs_left(&cooldown)), "{header}: {}", secs_left(&cooldown));
        }
    }

    /// As when several requests under way are answered 429 in turn.
    #[tokio::test]
    async fn shorter_429_does_not_shorten_the_pause() {
        let cooldown = Cooldown::default();
        assert!(cooldown.start(Duration::from_secs(300)));
        assert!(!cooldown.start(Duration::from_secs(1)), "no new pause, so no new warning");
        assert_eq!(secs_left(&cooldown), 300);
        assert!(!cooldown.start(Duration::from_secs(600)));
        assert_eq!(secs_left(&cooldown), 600);
    }

    /// A request waits to retry, for whatever reason, when another one is told to
    /// stay away for long.
    #[tokio::test]
    async fn waiting_retry_respects_a_pause_started_meanwhile() {
        const SLOW: RetryConfig = RetryConfig { base_delay: Duration::from_millis(500), ..PAUSING };
        for first in [(503, vec![]), (429, vec![]), (429, vec![("retry-after", "1")])] {
            let (url, counter) = mock_server_with_headers(vec![first.clone()]).await;
            let cooldown = Cooldown::default();
            let client = reqwest::Client::new();
            let usage = Usage::default();
            let request = send_with_cooldown(&usage, &SLOW, &cooldown, || client.get(&url).send());
            let other = async {
                while counter.load(Ordering::SeqCst) == 0 {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
                cooldown.start(Duration::from_secs(300));
            };
            let (result, ()) = tokio::join!(request, other);
            assert_paused(result.map(|resp| resp.status()));
            assert_eq!(counter.load(Ordering::SeqCst), 1, "{first:?}");
        }
    }
}
