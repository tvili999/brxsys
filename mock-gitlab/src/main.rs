//! A stand-in for GitLab's REST API, for developing and testing against. See README.md.

// For the `json!` of a merge request, which has many fields.
#![recursion_limit = "256"]

mod api;
mod auth;
mod control;
mod diff;
mod discussions;
mod error;
mod failures;
mod merge_requests;
mod model;
mod page;
mod paging;
mod params;
mod positions;
mod push;
mod sample;
#[cfg(test)]
mod tests;
mod traffic;
mod versions;

use std::{
    env,
    net::SocketAddr,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use axum::{Router, routing::get};
use tracing_subscriber::EnvFilter;

use model::Gitlab;
use traffic::Traffic;

const DEFAULT_URL: &str = "http://localhost:8929";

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

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let addr: SocketAddr = env::var("LISTEN_ADDR")
        .unwrap_or_else(|_| "0.0.0.0:8929".into())
        .parse()
        .expect("LISTEN_ADDR must be a valid socket address");
    let url = env::var("EXTERNAL_URL").unwrap_or_else(|_| DEFAULT_URL.into());

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("failed to bind listener");
    let mock = Mock::new(&url);
    tracing::info!(%addr, url = mock.url.base, "listening");

    // Not a graceful shutdown: a request that's never answered would hold it up.
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("failed to install SIGTERM handler");
    tokio::select! {
        served = axum::serve(listener, app(mock)) => served.expect("server error"),
        _ = tokio::signal::ctrl_c() => {},
        _ = term.recv() => {},
    }
}
