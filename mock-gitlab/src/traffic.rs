//! What happens to every request to the API besides being answered: it's written into the log,
//! counted for the rate limit, and fails when it's told to.

use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};

use axum::{
    body::{Body, Bytes, to_bytes},
    extract::{OriginalUri, Request, State},
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode, Uri},
    middleware::Next,
    response::{IntoResponse, Response},
};
use chrono::Utc;
use serde::Serialize;

use crate::{
    Shared,
    auth::{find_token, sent_token},
    error::too_many_requests,
    failures::{self, Active},
    model::time,
};

/// Requests kept in the log.
const KEPT: usize = 500;
/// How much of a body the log shows.
const SHOWN: usize = 4000;
const MAX_REQUEST: usize = 8 * 1024 * 1024;

#[derive(Default)]
pub struct Traffic {
    /// Oldest first.
    pub requests: VecDeque<Logged>,
    pub failures: Vec<Active>,
    /// Of requests and failures.
    pub last_id: u64,
    /// Goes up when a request arrives or is answered, for the page.
    pub changes: u64,
    /// By user, with an empty name for those without one.
    limits: HashMap<String, Limit>,
}

impl Traffic {
    pub fn reset(&mut self) {
        // The ids go on, because a request from before can still be waiting for its answer.
        *self = Self {
            last_id: self.last_id,
            changes: self.changes + 1,
            ..Self::default()
        };
    }
}

/// A request that arrived.
#[derive(Clone, Serialize)]
pub struct Logged {
    id: u64,
    at: String,
    method: String,
    /// With its parameters, but never with a token.
    path: String,
    /// Whose token it came with, also when that's expired or revoked.
    user: Option<&'static str>,
    /// The token's name, or `unknown`. `None` when there wasn't any.
    token: Option<&'static str>,
    body: String,
    /// `None` until it's answered.
    status: Option<u16>,
    /// The body of an error.
    error: String,
    milliseconds: Option<u64>,
    /// The client didn't wait for the answer.
    gave_up: bool,
}

/// A limit of requests in a time, counted from the first one.
pub struct Limit {
    limit: u32,
    seconds: u64,
    count: u32,
    /// When the count starts again, in seconds since 1970.
    until: i64,
}

impl Limit {
    pub fn new(limit: u32, seconds: u64) -> Self {
        Self {
            limit,
            seconds,
            count: 0,
            until: 0,
        }
    }

    /// Counts a request. Says whether it's refused, with the headers for its answer.
    pub fn count(&mut self) -> (bool, HeaderMap) {
        let now = Utc::now().timestamp();
        if self.until <= now {
            self.until = now + self.seconds as i64;
            self.count = 0;
        }
        self.count = self.count.saturating_add(1);
        let refused = self.count > self.limit;
        let mut headers = vec![
            ("ratelimit-name", "throttle_authenticated_api".to_owned()),
            ("ratelimit-limit", self.limit.to_string()),
            ("ratelimit-observed", self.count.to_string()),
            (
                "ratelimit-remaining",
                self.limit.saturating_sub(self.count).to_string(),
            ),
            ("ratelimit-reset", self.until.to_string()),
        ];
        if refused {
            headers.push(("retry-after", (self.until - now).to_string()));
        }
        let headers = headers.into_iter().filter_map(|(name, value)| {
            let name = HeaderName::from_static(name);
            Some((name, HeaderValue::from_str(&value).ok()?))
        });
        (refused, headers.collect())
    }
}

/// GitLab's default for a user.
impl Default for Limit {
    fn default() -> Self {
        Self::new(7200, 3600)
    }
}

/// A request being answered. When the client goes away the handler is dropped, and this with it.
struct Pending {
    mock: Shared,
    id: u64,
    since: Instant,
}

impl Pending {
    fn finish(&self, change: impl FnOnce(&mut Logged)) {
        let mut traffic = self.mock.traffic();
        traffic.changes += 1;
        let mut requests = traffic.requests.iter_mut();
        if let Some(logged) = requests.find(|logged| logged.id == self.id) {
            logged.milliseconds = Some(self.since.elapsed().as_millis() as u64);
            change(logged);
        }
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.finish(|logged| logged.gave_up = logged.status.is_none());
    }
}

pub async fn middleware(
    State(mock): State<Shared>,
    OriginalUri(uri): OriginalUri,
    request: Request,
    next: Next,
) -> Response {
    let (parts, body) = request.into_parts();
    let Ok(body) = to_bytes(body, MAX_REQUEST).await else {
        return StatusCode::PAYLOAD_TOO_LARGE.into_response();
    };
    let caller = {
        let gitlab = mock.gitlab();
        let sent = sent_token(&parts.headers, &uri);
        sent.map(|value| match find_token(&gitlab, &value) {
            Some(token) => (Some(gitlab.user(token.user).username), token.name),
            None => (None, "unknown"),
        })
    };
    let user = caller.and_then(|(user, _)| user);
    let pending = {
        let mut traffic = mock.traffic();
        traffic.last_id += 1;
        let logged = Logged {
            id: traffic.last_id,
            at: time(Utc::now()),
            method: parts.method.to_string(),
            path: without_token(&uri),
            user,
            token: caller.map(|(_, name)| name),
            body: shown(&body),
            status: None,
            error: String::new(),
            milliseconds: None,
            gave_up: false,
        };
        traffic.requests.push_back(logged);
        traffic.changes += 1;
        if traffic.requests.len() > KEPT {
            traffic.requests.pop_front();
        }
        Pending {
            mock: mock.clone(),
            id: traffic.last_id,
            since: Instant::now(),
        }
    };

    let (fate, (refused, headers)) = {
        let mut traffic = mock.traffic();
        let failures = &mut traffic.failures;
        let mut fate = failures::fate(failures, parts.method.as_str(), uri.path(), user);
        let limited = fate.limited.take().unwrap_or_else(|| {
            let limit = traffic.limits.entry(user.unwrap_or_default().to_owned());
            limit.or_default().count()
        });
        (fate, limited)
    };
    let mut response = if fate.no_answer {
        std::future::pending().await
    } else if refused {
        too_many_requests()
    } else if let Some(status) = fate.error {
        failures::error(status)
    } else {
        let writes = !parts.method.is_safe();
        let response = next.run(Request::from_parts(parts, Body::from(body))).await;
        if writes && response.status().is_success() {
            mock.gitlab().revision += 1;
        }
        response
    };
    response.headers_mut().extend(headers);
    tokio::time::sleep(Duration::from_secs_f64(fate.delay)).await;

    let (parts, body) = response.into_parts();
    let body = to_bytes(body, usize::MAX).await.unwrap_or_default();
    pending.finish(|logged| {
        logged.status = Some(parts.status.as_u16());
        if !parts.status.is_success() {
            logged.error = shown(&body);
        }
    });
    Response::from_parts(parts, Body::from(body))
}

fn shown(body: &Bytes) -> String {
    let text = String::from_utf8_lossy(body);
    match text.char_indices().nth(SHOWN) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.into_owned(),
    }
}

/// The address as it arrived, with a `private_token` in it left out.
fn without_token(uri: &Uri) -> String {
    let query = uri.query().unwrap_or_default();
    let query: Vec<&str> = query
        .split('&')
        .map(|pair| match pair.starts_with("private_token=") {
            true => "private_token=…",
            false => pair,
        })
        .collect();
    let query = query.join("&");
    let separator = if query.is_empty() { "" } else { "?" };
    format!("{}{separator}{query}", uri.path())
}
