//! A stand-in for GitLab's REST API, for developing and testing against. See README.md. It's a
//! library too, so that another crate's tests can run it.

// For the `json!` of a merge request, which has many fields.
#![recursion_limit = "256"]

mod accepting;
mod api;
mod auth;
mod changing_projects;
mod commits;
mod control;
mod diff;
mod discussions;
mod error;
mod failures;
mod merge_requests;
mod merging;
mod model;
mod page;
mod paging;
mod params;
mod pipelines;
mod positions;
mod projects;
mod push;
mod rebasing;
mod refs;
mod replaying;
mod repository;
mod sample;
mod situations;
#[cfg(test)]
mod tests;
mod traffic;
mod versions;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use axum::{Router, routing::get};

use model::Gitlab;
use traffic::Traffic;

pub const DEFAULT_URL: &str = "http://localhost:8929";

/// The address the mock is known by, as GitLab's `external_url`.
struct ExternalUrl {
    /// The whole address, without a slash at its end.
    base: String,
    /// The path in it that everything is under, e.g. `/gitlab`, or empty.
    path: String,
}

impl ExternalUrl {
    fn new(url: &str) -> Self {
        let base = url.trim_end_matches('/').to_owned();
        let host = base.find("://").map_or(0, |at| at + 3);
        let path = base[host..]
            .find('/')
            .map_or(String::new(), |at| base[host + at..].to_owned());
        Self { base, path }
    }
}

struct Mock {
    url: ExternalUrl,
    gitlab: Mutex<Gitlab>,
    traffic: Mutex<Traffic>,
}

type Shared = Arc<Mock>;

impl Mock {
    fn new(url: &str) -> Shared {
        Arc::new(Self {
            url: ExternalUrl::new(url),
            gitlab: Mutex::new(sample::gitlab()),
            traffic: Mutex::default(),
        })
    }

    fn gitlab(&self) -> MutexGuard<'_, Gitlab> {
        self.gitlab.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn traffic(&self) -> MutexGuard<'_, Traffic> {
        self.traffic.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A mock with the sample data, known by the address `url`.
pub fn router(url: &str) -> Router {
    app(Mock::new(url))
}

fn app(mock: Shared) -> Router {
    let path = mock.url.path.clone();
    let router = Router::new()
        .nest("/api/v4", api::router(mock.clone()))
        .nest("/mock", control::router())
        .merge(page::router())
        .with_state(mock.clone());
    if path.is_empty() {
        router
    } else {
        let home = Router::new().route(&format!("{path}/"), get(page::page));
        Router::new()
            .nest(&path, router)
            .merge(home.with_state(mock))
    }
}
