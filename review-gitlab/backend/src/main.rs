//! Merge requests from GitLab, for the `repos` viewer: a review provider with the servers
//! that were set up, each read with the token of the user who asks.

mod address;
mod commits;
mod crypto;
mod discussions;
mod error;
mod gitlab;
mod graph;
mod keys;
mod listing;
mod merging;
mod positions;
mod projects;
mod reviews;
mod servers;
mod spa;
mod store;
mod system;
#[cfg(test)]
mod tests;
mod user;

use std::{
    env,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
};

use axum::{
    Json, Router,
    http::{HeaderValue, header::CACHE_CONTROL},
    routing::get,
};
use serde::Serialize;
use tower_http::{set_header::SetResponseHeaderLayer, trace::TraceLayer};
use tracing_subscriber::EnvFilter;

#[derive(Clone)]
pub struct AppState {
    pub store: Arc<store::Store>,
    pub gitlab: Arc<gitlab::Gitlab>,
    pub keys: Arc<keys::Keys>,
    /// Whether servers in private networks can be without TLS, for development.
    pub allow_http: bool,
}

#[derive(Serialize)]
struct Health {
    status: &'static str,
    version: &'static str,
}

async fn health() -> Json<Health> {
    Json(Health {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
    })
}

fn app(state: AppState, static_dir: Option<PathBuf>) -> Router {
    let api = Router::new()
        .route("/health", get(health))
        .merge(servers::router());
    // The package's own API under /api. The provider API is at its own paths.
    let router = Router::new()
        .nest("/api", api)
        .merge(reviews::router())
        .merge(commits::router())
        .merge(discussions::router())
        .merge(merging::router())
        .merge(projects::router())
        .merge(listing::router())
        .merge(graph::router())
        // The answers are one user's, so the browser doesn't keep them for the next one.
        .layer(SetResponseHeaderLayer::overriding(
            CACHE_CONTROL,
            HeaderValue::from_static("no-store"),
        ))
        .with_state(state);

    // In dev, Vite serves the frontend and proxies the APIs here.
    let router = match static_dir {
        Some(dir) => router.fallback_service(spa::router(&dir)),
        None => router,
    };

    router.layer(TraceLayer::new_for_http())
}

async fn shutdown_signal() {
    let ctrl_c = tokio::signal::ctrl_c();
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("failed to install SIGTERM handler");
    tokio::select! {
        _ = ctrl_c => {},
        _ = term.recv() => {},
    }
    tracing::info!("shutting down");
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let addr: SocketAddr = env::var("LISTEN_ADDR")
        .unwrap_or_else(|_| "0.0.0.0:8080".into())
        .parse()
        .expect("LISTEN_ADDR must be a valid socket address");
    let static_dir = env::var_os("STATIC_DIR").map(PathBuf::from);
    let data_dir = env::var("DATA_DIR").unwrap_or_else(|_| "/data".into());
    let store = store::Store::open(Path::new(&data_dir))
        .await
        .unwrap_or_else(|err| panic!("{err}"));
    let state = AppState {
        store: Arc::new(store),
        gitlab: Arc::new(gitlab::Gitlab::new(gitlab::Limits::default())),
        keys: Arc::default(),
        allow_http: env::var("ALLOW_HTTP").is_ok_and(|value| value == "1"),
    };

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("failed to bind listener");
    tracing::info!(%addr, ?static_dir, "listening");
    tokio::spawn(system::register_pages());

    axum::serve(listener, app(state, static_dir))
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("server error");
}
