mod agent;
mod api;
mod attachments;
mod automations;
mod boards;
mod comments;
mod db;
mod error;
mod events;
mod folders;
mod metadata;
mod patch;
mod pipelines;
mod scripts;
mod settings;
mod skills;
mod spa;
mod system;
mod task_lookup;
mod task_views;
mod tasks;
mod types;
mod user;

use std::{env, net::SocketAddr, path::PathBuf, sync::Arc};

use axum::Router;
use sqlx::SqlitePool;
use tower_http::trace::TraceLayer;
use tracing_subscriber::EnvFilter;

#[derive(Clone)]
pub struct AppState {
    pub db: SqlitePool,
    pub events: events::Events,
    /// The data dir, where attachments' files are kept.
    pub files: Arc<PathBuf>,
    pub automations: Arc<automations::Automations>,
    /// The tabs other packages add to tasks.
    pub views: task_views::TaskViews,
}

fn app(state: AppState, static_dir: Option<PathBuf>) -> Router {
    // What other packages call by a contract is at the app's root, beside `/api`: the agent's skills
    // (see `brxsys-tool-api`), and finding tasks (see `brxsys-task-lookup-api`).
    let router = Router::new()
        .nest("/api", api::router(state.clone()))
        .merge(skills::router().with_state(state.clone()))
        .merge(task_lookup::router().with_state(state));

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
    // reqwest's TLS (for a remote system in dev) needs a crypto provider; it's ring.
    let _ = rustls::crypto::ring::default_provider().install_default();

    let addr: SocketAddr = env::var("LISTEN_ADDR")
        .unwrap_or_else(|_| "0.0.0.0:8080".into())
        .parse()
        .expect("LISTEN_ADDR must be a valid socket address");
    let static_dir = env::var_os("STATIC_DIR").map(PathBuf::from);
    let data_dir = PathBuf::from(env::var_os("DATA_DIR").unwrap_or_else(|| "/data".into()));

    let db = db::open(&data_dir.join("board.db"))
        .await
        .expect("failed to open the database");
    if let Err(err) = attachments::remove_unfinished_uploads(&data_dir).await {
        tracing::warn!(%err, "couldn't clean up unfinished uploads");
    }
    let state = AppState {
        db,
        events: events::Events::new(),
        files: Arc::new(data_dir.clone()),
        automations: Arc::new(automations::Automations::new(
            agent::Agent::from_env(),
            scripts::Scripts::from_env(),
            env::var("BRXSYS_PKG_NAME").unwrap_or_else(|_| "kanban".into()),
        )),
        views: task_views::TaskViews::default(),
    };

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("failed to bind listener");
    tracing::info!(%addr, ?static_dir, ?data_dir, "listening");
    tokio::spawn(system::register_pages());
    tokio::spawn(automations::Automations::follow(state.clone()));
    tokio::spawn(state.views.clone().follow());

    axum::serve(listener, app(state, static_dir))
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("server error");
}
