//! Serves the pages, keeps each user's favorite projects, and lists the viewer's tab for the kanban's
//! tasks. The projects and the merge requests don't come
//! through here: the page asks their provider from the browser, as the signed-in user (see
//! `provider-api`).

mod favorites;
mod spa;
mod system;
mod task_view;
mod user;

use std::{
    env,
    net::SocketAddr,
    path::{Path, PathBuf},
};

use axum::{Json, Router, routing::get};
use favorites::Store;
use serde::Serialize;
use tower_http::trace::TraceLayer;
use tracing_subscriber::EnvFilter;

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

fn app(store: Store, static_dir: Option<PathBuf>) -> Router {
    let router = Router::new()
        .route("/api/health", get(health))
        .merge(favorites::router(store))
        .merge(task_view::router());

    // In dev, Vite serves the frontend and proxies /api here.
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
    let store = Store::open(Path::new(&data_dir))
        .await
        .unwrap_or_else(|error| panic!("{error}"));

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("failed to bind listener");
    tracing::info!(%addr, ?static_dir, "listening");
    tokio::spawn(system::register_pages());

    axum::serve(listener, app(store, static_dir))
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("server error");
}
