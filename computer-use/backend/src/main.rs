mod agent;
mod db;
mod error;
mod sessions;
mod skills;
mod spa;
mod system;
mod user;

#[cfg(test)]
mod tests;

use std::{
    env,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
};

use axum::{
    Json, Router,
    http::{HeaderMap, header::CACHE_CONTROL},
    response::{Html, IntoResponse},
    routing::get,
};
use serde::Serialize;
use sqlx::SqlitePool;
use tower_http::{services::ServeDir, trace::TraceLayer};
use tracing_subscriber::EnvFilter;

use crate::{agent::Agent, system::System};

#[derive(Clone)]
pub struct AppState {
    pub db: SqlitePool,
    pub system: System,
    pub agent: Agent,
    /// Held while a session is started, so that starts at the same time (a double click, a retry)
    /// make one session: see `sessions::start`.
    pub starting: Arc<tokio::sync::Mutex<()>>,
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

/// The app's page, for whatever path it's opened at. The build's URLs are relative, so it gets a
/// `<base>` at where the system serves the app (`X-Forwarded-Prefix`, e.g. `/pkg/computer-use`):
/// they, and the app's own, then resolve from there and not from the path, e.g. `/env/<name>`.
async fn index(page: Arc<String>, headers: HeaderMap) -> impl IntoResponse {
    let prefix = headers
        .get("x-forwarded-prefix")
        .and_then(|value| value.to_str().ok())
        .filter(|prefix| {
            prefix
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "/_.-".contains(c))
        })
        .unwrap_or_default()
        .trim_end_matches('/');
    let base = format!("<head>\n    <base href=\"{prefix}/\" />");
    (
        [(CACHE_CONTROL, "no-cache")],
        Html(page.replacen("<head>", &base, 1)),
    )
}

fn app(state: AppState, static_dir: Option<PathBuf>) -> Router {
    let api = Router::new()
        .route("/health", get(health))
        .merge(sessions::router())
        .merge(skills::api());
    // The app's own API under /api; the skills API (for the agent) at its own paths.
    let router = Router::new()
        .nest("/api", api)
        .merge(skills::router())
        .with_state(state);

    // In dev, Vite serves the frontend and proxies /api here.
    let router = match static_dir {
        Some(dir) => router.fallback_service(frontend(&dir)),
        None => router,
    };

    router.layer(TraceLayer::new_for_http())
}

/// The built frontend in `dir`: the page for `/` and client-side routes, and the build's files,
/// with `Cache-Control` set (see `spa`).
fn frontend(dir: &Path) -> Router {
    let page = std::fs::read_to_string(dir.join("index.html"))
        .map(Arc::new)
        .expect("STATIC_DIR must have an index.html");
    let page = move |headers| index(Arc::clone(&page), headers);
    // Directories (e.g. /) aren't served as their index.html, which needs its <base> too.
    let files = ServeDir::new(dir)
        .append_index_html_on_directories(false)
        .fallback(get(page.clone()));
    spa::with_cache_control(
        Router::new()
            .route("/", get(page))
            .nest_service("/assets", spa::assets(dir))
            .fallback_service(files),
    )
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
    let db = db::open(&data_dir.join("computer-use.db"))
        .await
        .expect("failed to open the database");
    let system = System::from_env();
    let agent = Agent::from_env(system.clone());

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("failed to bind listener");
    tracing::info!(%addr, ?static_dir, agent = agent.package, "listening");
    tokio::spawn(system::register_pages());

    let state = AppState {
        db,
        system,
        agent,
        starting: Arc::default(),
    };
    axum::serve(listener, app(state, static_dir))
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("server error");
}
