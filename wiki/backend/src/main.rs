mod api;
mod comments;
mod db;
mod error;
mod events;
mod files;
mod pages;
mod patch;
mod search;
mod skills;
mod spa;
mod system;
mod tools;
mod user;
mod versions;

use std::{env, net::SocketAddr, path::PathBuf, sync::Arc};

use axum::Router;
use sqlx::SqlitePool;
use tower_http::trace::TraceLayer;
use tracing_subscriber::EnvFilter;

#[derive(Clone)]
pub struct AppState {
    pub db: SqlitePool,
    pub events: events::Events,
    /// The data dir, where the pages' files are kept.
    pub data_dir: Arc<PathBuf>,
    pub search: search::Search,
}

fn app(state: AppState, static_dir: Option<PathBuf>) -> Router {
    let router = Router::new()
        .nest("/api", api::router(state.clone()))
        .merge(tools::router().with_state(state))
        .merge(skills::router());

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

    let db = db::open(&data_dir.join("wiki.db"))
        .await
        .expect("failed to open the database");
    if let Err(err) = files::remove_unfinished_uploads(&data_dir).await {
        tracing::warn!(%err, "couldn't clean up unfinished uploads");
    }
    let state = AppState {
        db,
        events: events::Events::new(),
        data_dir: Arc::new(data_dir.clone()),
        search: search::Search::new(search::Providers::from_env()),
    };

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("failed to bind listener");
    tracing::info!(%addr, ?static_dir, ?data_dir, "listening");
    tokio::spawn(system::register_pages());
    search::start(&state);

    axum::serve(listener, app(state, static_dir))
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("server error");
}
