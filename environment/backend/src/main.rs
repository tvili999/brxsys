mod error;
mod registry;
mod spa;
mod system;
mod system_api;
mod tools;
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
    extract::{self, State},
    http::{HeaderMap, header::CACHE_CONTROL},
    response::{Html, IntoResponse},
    routing::get,
};
use brxsys_environment_provider_api::{NAMES_PATH, NameCheck};
use serde::Serialize;
use tower_http::{services::ServeDir, trace::TraceLayer};
use tracing_subscriber::EnvFilter;

use crate::{
    registry::{Registry, Snapshot},
    system_api::SystemApi,
    user::{Caller, User},
};

#[derive(Clone)]
pub struct AppState {
    pub registry: Arc<Registry>,
    /// The shell calls waiting for their provider, and what those nobody read got.
    pub shell_calls: Arc<tools::ShellCalls>,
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

/// The providers and their environments, asked again for the page.
async fn environments(_user: User, State(state): State<AppState>) -> Json<Snapshot> {
    Json(state.registry.fresh().await)
}

/// Whether a new environment may have the name: for providers' create forms (and the page).
async fn check_name(
    _caller: Caller,
    State(state): State<AppState>,
    extract::Path(name): extract::Path<String>,
) -> Json<NameCheck> {
    Json(state.registry.check_name(&name).await)
}

/// The app's page, for whatever path it's opened at. The build's URLs are relative, so it gets a
/// `<base>` at where the system serves the app (`X-Forwarded-Prefix`, e.g. `/pkg/environment`):
/// they, and the app's own, then resolve from there and not from the path, e.g.
/// `/environments/<name>`.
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
        .route("/environments", get(environments));
    // The app's own API under /api; the tool API (for the agent) and the providers' at their own
    // paths.
    let router = Router::new()
        .nest("/api", api)
        .route(&format!("{NAMES_PATH}/{{name}}"), get(check_name))
        .merge(tools::router())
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
    // reqwest's TLS (for a remote system in dev) needs a crypto provider; it's ring.
    let _ = rustls::crypto::ring::default_provider().install_default();

    let addr: SocketAddr = env::var("LISTEN_ADDR")
        .unwrap_or_else(|_| "0.0.0.0:8080".into())
        .parse()
        .expect("LISTEN_ADDR must be a valid socket address");
    let static_dir = env::var_os("STATIC_DIR").map(PathBuf::from);
    let registry = Arc::new(Registry::new(SystemApi::from_env()));
    registry.refresh_regularly();

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("failed to bind listener");
    tracing::info!(%addr, ?static_dir, "listening");
    tokio::spawn(system::register_pages());

    axum::serve(
        listener,
        app(
            AppState {
                registry,
                shell_calls: Arc::default(),
            },
            static_dir,
        ),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await
    .expect("server error");
}
