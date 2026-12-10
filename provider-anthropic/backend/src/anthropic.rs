//! The Anthropic API: where it is, the headers every call carries, and what its errors mean to
//! the agent.

use std::{
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use axum::http::{HeaderMap, Method, StatusCode};
use brxsys_provider_api::Event;
use serde_json::Value;

pub const BASE_URL: &str = "https://api.anthropic.com";
/// The API version the requests are written for (`anthropic-version`): a newer one may change
/// what a request means, so it's a deliberate upgrade.
pub const VERSION: &str = "2026-10-21";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// How long the API may send nothing, e.g. while the model thinks, before the connection is taken
/// for dead.
const READ_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// How long checking a key may take.
const CHECK_TIMEOUT: Duration = Duration::from_secs(30);
/// How much of an error body that isn't the API's JSON is kept, e.g. a proxy's HTML page.
const MAX_ERROR_TEXT: usize = 500;

pub struct Api {
    http: reqwest::Client,
    base_url: String,
}

/// A call that failed, as the agent hears of it.
#[derive(Debug)]
pub struct Failure {
    /// The response's, when there was one.
    pub status: Option<StatusCode>,
    /// An `error` event.
    pub event: Event,
}

impl Api {
    pub fn new(base_url: &str) -> Arc<Self> {
        // reqwest's TLS needs a crypto provider (see main.rs); tests build one without main.
        let _ = rustls::crypto::ring::default_provider().install_default();
        let http = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(READ_TIMEOUT)
            .build()
            .expect("the HTTP client builds");
        Arc::new(Self {
            http,
            base_url: base_url.trim_end_matches('/').to_owned(),
        })
    }

    fn call(&self, method: Method, path: &str, key: &str) -> reqwest::RequestBuilder {
        self.http
            .request(method, format!("{}{path}", self.base_url))
            .header("x-api-key", key)
            .header("anthropic-version", VERSION)
    }

    /// Whether the API takes `key`, without spending tokens: listing the models is free. Err is
    /// why not, for people.
    pub async fn check(&self, key: &str) -> Result<(), String> {
        let response = self
            .call(Method::GET, "/v1/models?limit=1", key)
            .timeout(CHECK_TIMEOUT)
            .send()
            .await
            .map_err(|err| format!("couldn't reach the Anthropic API: {err}"))?;
        if response.status().is_success() {
            return Ok(());
        }
        Err(Failure::read(response).await.message().to_owned())
    }

    /// Sends a Messages API request. Ok is the response, its events still to come.
    pub async fn messages(&self, key: &str, body: &Value) -> Result<reqwest::Response, Failure> {
        let response = self
            .call(Method::POST, "/v1/messages", key)
            .json(body)
            .send()
            .await
            .map_err(|err| Failure {
                status: None,
                event: Event::error(format!("couldn't reach the Anthropic API: {err}"), true),
            })?;
        if response.status().is_success() {
            Ok(response)
        } else {
            Err(Failure::read(response).await)
        }
    }
}

impl Failure {
    /// The failure an error response says: its status, headers and body, normally the API's
    /// `{"type": "error", "error": {"type": ..., "message": ...}}`.
    async fn read(response: reqwest::Response) -> Self {
        let status = response.status();
        let headers = response.headers().clone();
        let body = response.bytes().await.unwrap_or_default();
        let error = match serde_json::from_slice::<Value>(&body) {
            Ok(mut body) if body["error"].is_object() => body["error"].take(),
            _ => {
                let text = String::from_utf8_lossy(&body);
                let text = text.trim();
                let end = text.floor_char_boundary(MAX_ERROR_TEXT);
                serde_json::json!({ "message": &text[..end] })
            }
        };
        Self {
            status: Some(status),
            event: error_event(Some(status), &error, Some(&headers)),
        }
    }

    pub fn message(&self) -> &str {
        match &self.event {
            Event::Error { message, .. } => message,
            _ => "",
        }
    }

    /// Whether the API refused the request as it was written (400), as opposed to its account,
    /// e.g. a spend limit, which says so with the same status.
    pub fn refused_as_written(&self) -> bool {
        self.status == Some(StatusCode::BAD_REQUEST)
            && matches!(self.event, Event::Error { kind: None, .. })
    }
}

/// The `error` event for an error of the API: from a response (with its status and headers) or
/// from the stream (an `error` event, after the response began). `error` is the API's error
/// object: `type`, `message` and maybe `details.error_code`.
pub fn error_event(
    status: Option<StatusCode>,
    error: &Value,
    headers: Option<&HeaderMap>,
) -> Event {
    let kind = error["type"].as_str().unwrap_or_default();
    let code = error["details"]["error_code"].as_str().unwrap_or_default();
    let text = error["message"]
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .unwrap_or(match kind {
            "" => "no details",
            kind => kind,
        });
    let message = match status {
        Some(status) => format!("the Anthropic API answered {status}: {text}"),
        None => format!("the Anthropic API failed: {text}"),
    };

    if usage_limit(status, kind, code, text) {
        // The API says when access resumes only in the message's words; a header is the only
        // reliable time.
        let resets_at = headers.and_then(retry_after);
        return Event::usage_limit(message, resets_at);
    }
    // The API says whether to try again when it knows better than the status.
    let told = headers
        .and_then(|headers| headers.get("x-should-retry"))
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<bool>().ok());
    let retryable = told.unwrap_or(match status {
        // Timeouts, conflicts, rate limits, the API's own errors and overloads (529).
        Some(status) => matches!(status.as_u16(), 408 | 409 | 429) || status.is_server_error(),
        None => matches!(
            kind,
            "overloaded_error" | "api_error" | "rate_limit_error" | "timeout_error"
        ),
    });
    Event::error(message, retryable)
}

/// Whether an error says the account can't spend more for now: a spend limit set in the
/// Console (400, "You have reached your specified ... API usage limits"), the tier's or the
/// contract's monthly cap (429 with an error code), or no credit or billing (402,
/// `billing_error`, or "Your credit balance is too low").
fn usage_limit(status: Option<StatusCode>, kind: &str, code: &str, message: &str) -> bool {
    status == Some(StatusCode::PAYMENT_REQUIRED)
        || kind == "billing_error"
        || matches!(
            code,
            "enforced_spend_limit_reached"
                | "contract_spend_limit_reached"
                | "linked_organization_spend_limit_reached"
        )
        || message.starts_with("You have reached your specified")
        || message.contains("credit balance is too low")
}

/// When `retry-after` (seconds) says to try again, in Unix seconds.
fn retry_after(headers: &HeaderMap) -> Option<u64> {
    let seconds: u64 = headers
        .get("retry-after")?
        .to_str()
        .ok()?
        .trim()
        .parse()
        .ok()?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
    Some(now.saturating_add(seconds))
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;
    use brxsys_provider_api::ErrorKind;
    use serde_json::json;

    use super::*;

    fn from_status(status: u16, error: Value) -> Event {
        error_event(Some(StatusCode::from_u16(status).unwrap()), &error, None)
    }

    fn retryable(event: &Event) -> bool {
        match event {
            Event::Error {
                retryable, kind, ..
            } => *retryable && kind.is_none(),
            _ => panic!("not an error: {event:?}"),
        }
    }

    fn is_usage_limit(event: &Event) -> bool {
        matches!(
            event,
            Event::Error {
                kind: Some(ErrorKind::UsageLimit),
                retryable: false,
                ..
            }
        )
    }

    #[test]
    fn tells_what_may_work_again() {
        let error = |kind: &str| json!({"type": kind, "message": "m"});
        assert!(!retryable(&from_status(401, error("authentication_error"))));
        assert!(!retryable(&from_status(403, error("permission_error"))));
        assert!(!retryable(&from_status(
            400,
            error("invalid_request_error")
        )));
        assert!(!retryable(&from_status(404, error("not_found_error"))));
        assert!(retryable(&from_status(429, error("rate_limit_error"))));
        assert!(retryable(&from_status(500, error("api_error"))));
        assert!(retryable(&from_status(529, error("overloaded_error"))));
        // In the stream, the error's type says.
        assert!(retryable(&error_event(
            None,
            &error("overloaded_error"),
            None
        )));
        assert!(!retryable(&error_event(
            None,
            &error("invalid_request_error"),
            None
        )));

        let mut headers = HeaderMap::new();
        headers.insert("x-should-retry", HeaderValue::from_static("false"));
        let told = error_event(
            Some(StatusCode::INTERNAL_SERVER_ERROR),
            &error("api_error"),
            Some(&headers),
        );
        assert!(!retryable(&told));

        let Event::Error { message, .. } = from_status(401, error("authentication_error")) else {
            unreachable!()
        };
        assert_eq!(message, "the Anthropic API answered 401 Unauthorized: m");
    }

    #[test]
    fn knows_a_spent_account() {
        let set_limit = json!({"type": "invalid_request_error", "message": "You have reached your specified API usage limits. You will regain access on 2027-01-01 at 00:00 UTC."});
        assert!(is_usage_limit(&from_status(400, set_limit)));
        let workspace = json!({"type": "invalid_request_error", "message": "You have reached your specified workspace API usage limits."});
        assert!(is_usage_limit(&from_status(400, workspace)));
        let cap = json!({"type": "rate_limit_error", "message": "You have reached your API usage limits", "details": {"error_code": "enforced_spend_limit_reached"}});
        assert!(is_usage_limit(&from_status(429, cap)));
        let credit = json!({"type": "invalid_request_error", "message": "Your credit balance is too low to access the Anthropic API."});
        assert!(is_usage_limit(&from_status(400, credit)));
        let billing = json!({"type": "billing_error", "message": "m"});
        assert!(is_usage_limit(&from_status(402, billing.clone())));
        assert!(is_usage_limit(&error_event(None, &billing, None)));
        // An ordinary rate limit isn't one.
        let rate = json!({"type": "rate_limit_error", "message": "Number of request tokens has exceeded your per-minute rate limit"});
        assert!(!is_usage_limit(&from_status(429, rate)));

        let mut headers = HeaderMap::new();
        headers.insert("retry-after", HeaderValue::from_static("60"));
        let error = json!({"type": "billing_error", "message": "m"});
        let Event::Error { resets_at, .. } =
            error_event(Some(StatusCode::PAYMENT_REQUIRED), &error, Some(&headers))
        else {
            unreachable!()
        };
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        assert!(resets_at.is_some_and(|at| at >= now + 59 && at <= now + 61));
    }
}
