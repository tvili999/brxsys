//! Failures on demand: each is on from when it's added until it's removed.

use axum::{
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};

use crate::{
    error::{ApiError, ApiResult},
    traffic::Limit,
};

const MAX_SECONDS: f64 = 600.0;

/// What to fail with, and which requests: all of them, unless something narrows it.
#[derive(Clone, Deserialize, Serialize)]
pub struct Failure {
    #[serde(flatten)]
    pub effect: Effect,
    #[serde(default)]
    method: Option<String>,
    /// A part of the path, e.g. `/discussions`.
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    user: Option<String>,
    /// How many more requests it's for. It's gone after them.
    #[serde(default)]
    times: Option<u32>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Effect {
    /// The request isn't carried out.
    Error { status: u16 },
    /// The request isn't carried out, and never answered.
    NoAnswer,
    /// The request is carried out at once, and only its answer is late. A client that doesn't wait
    /// for it doesn't know that it was.
    Delay { seconds: f64 },
    /// Only so many requests in a time.
    RateLimit {
        #[serde(default)]
        limit: u32,
        #[serde(default = "minute")]
        seconds: u64,
    },
}

fn minute() -> u64 {
    60
}

pub struct Active {
    pub id: u64,
    pub failure: Failure,
    limit: Option<Limit>,
}

/// What happens to one request.
#[derive(Default)]
pub struct Fate {
    pub delay: f64,
    pub no_answer: bool,
    pub error: Option<StatusCode>,
    /// Whether the rate limit refuses it, with its headers.
    pub limited: Option<(bool, HeaderMap)>,
}

impl Failure {
    pub fn check(&self) -> ApiResult<()> {
        let problem = match self.effect {
            Effect::Error { status } if !(400..600).contains(&status) => {
                "status must be from 400 to 599"
            }
            Effect::Delay { seconds } if !(0.0..=MAX_SECONDS).contains(&seconds) => {
                "seconds must be from 0 to 600"
            }
            Effect::RateLimit { seconds, .. } if !(1..=3600).contains(&seconds) => {
                "seconds must be from 1 to 3600"
            }
            _ if self.times == Some(0) => "times must be at least 1",
            _ => return Ok(()),
        };
        Err(ApiError::invalid(problem))
    }

    fn is_for(&self, method: &str, path: &str, user: Option<&str>) -> bool {
        // An empty text narrows nothing, as from a form.
        let asked = |text: &Option<String>| text.clone().filter(|text| !text.is_empty());
        asked(&self.method).is_none_or(|it| it.eq_ignore_ascii_case(method))
            && asked(&self.path).is_none_or(|it| path.contains(&it))
            && asked(&self.user).is_none_or(|it| Some(it.as_str()) == user)
    }
}

impl Active {
    pub fn new(id: u64, failure: Failure) -> Self {
        let limit = match failure.effect {
            Effect::RateLimit { limit, seconds } => Some(Limit::new(limit, seconds)),
            _ => None,
        };
        Self { id, failure, limit }
    }
}

/// Decides about a request that arrived. All the failures that are for it apply.
pub fn fate(failures: &mut Vec<Active>, method: &str, path: &str, user: Option<&str>) -> Fate {
    let mut fate = Fate::default();
    for active in failures.iter_mut() {
        if !active.failure.is_for(method, path, user) {
            continue;
        }
        match active.failure.effect {
            Effect::Error { status } => fate.error = StatusCode::from_u16(status).ok(),
            Effect::NoAnswer => fate.no_answer = true,
            Effect::Delay { seconds } => fate.delay += seconds,
            Effect::RateLimit { .. } => fate.limited = active.limit.as_mut().map(Limit::count),
        }
        if let Some(times) = &mut active.failure.times {
            *times -= 1;
        }
    }
    failures.retain(|active| active.failure.times != Some(0));
    fate
}

/// An error in the form it comes in: what's in front of GitLab answers with a page.
pub fn error(status: StatusCode) -> Response {
    let text = format!(
        "{} {}",
        status.as_u16(),
        status.canonical_reason().unwrap_or("Error")
    );
    match status.as_u16() {
        429 => crate::error::too_many_requests(),
        502..=504 => {
            let page = format!(
                "<!DOCTYPE html>\n<html><head><title>GitLab is not responding ({})</title></head>\
                 <body><h1>{text}</h1></body></html>\n",
                status.as_u16()
            );
            (status, [(header::CONTENT_TYPE, "text/html")], page).into_response()
        }
        _ => ApiError::new(status, serde_json::json!({ "message": text })).into_response(),
    }
}
