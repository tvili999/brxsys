mod db;
mod error;
mod level;
mod maker;
mod models;
mod output;
mod request;
mod settings;
mod shape;
mod skills;
mod spa;
mod system;
mod uis;
mod user;

#[cfg(test)]
mod tests;

use std::{env, net::SocketAddr, path::PathBuf};

use axum::{Json, Router, routing::get};
use serde_json::{Value, json};
use tower_http::trace::TraceLayer;
use tracing_subscriber::EnvFilter;

use crate::{maker::Maker, models::Models};

async fn health() -> Json<Value> {
    Json(json!({ "status": "ok", "version": env!("CARGO_PKG_VERSION") }))
}

fn app(maker: Maker, static_dir: Option<PathBuf>) -> Router {
    let api = Router::new()
        .route("/health", get(health))
        .merge(uis::api())
        .merge(settings::api().with_state(maker.settings.clone()));
    // The app's own API under /api; what the agent calls at its own paths.
    let router = Router::new()
        .nest("/api", api)
        .merge(uis::router())
        .merge(skills::router())
        .with_state(maker);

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
    let data_dir = PathBuf::from(env::var_os("DATA_DIR").unwrap_or_else(|| "/data".into()));
    let db = db::open(&data_dir.join("ui-maker.db"))
        .await
        .expect("failed to open the database");
    let maker = Maker::start(db, Models::from_env())
        .await
        .expect("failed to read the database");

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("failed to bind listener");
    tracing::info!(%addr, ?static_dir, "listening");
    tokio::spawn(system::register_pages());
    axum::serve(listener, app(maker, static_dir))
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("server error");
}
