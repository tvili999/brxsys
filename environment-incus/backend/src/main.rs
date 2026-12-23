mod brx;
mod error;
mod incus;
mod names;
mod provider;
mod shells;
mod snapshots;
mod spa;
mod system;
#[cfg(test)]
mod tests;
mod user;
mod vms;

use std::{
    env,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
};

use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, header::CACHE_CONTROL},
    response::{Html, IntoResponse},
    routing::get,
};
use serde::Serialize;
use serde_json::Value;
use tower_http::{services::ServeDir, trace::TraceLayer};
use tracing_subscriber::EnvFilter;

#[derive(Clone)]
pub struct AppState {
    pub incus: incus::Incus,
    pub vms: Arc<vms::Vms>,
    pub shells: Arc<shells::Shells>,
    /// The environment core, for checking new names.
    pub core: names::Core,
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

#[derive(Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum Status {
    Running {
        version: String,
        storage: String,
        instances: usize,
        /// Whether it can run VMs: QEMU is there, and the kernel has what it needs.
        vms: bool,
        /// Whether it can run containers (LXC).
        containers: bool,
    },
    /// Incus isn't there or doesn't answer, with why.
    Unavailable { error: String },
}

/// Whether Incus runs, and what it has.
async fn status(_user: user::User, State(state): State<AppState>) -> Json<Status> {
    let status = async {
        let server = state.incus.get("/1.0").await?;
        let instances = state.incus.get("/1.0/instances").await?;
        let field = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        Ok::<_, incus::Error>(Status::Running {
            version: field(&server["environment"]["server_version"]),
            storage: field(&server["environment"]["storage"]),
            instances: instances.as_array().map_or(0, Vec::len),
            // The drivers that work, e.g. "lxc | qemu".
            vms: field(&server["environment"]["driver"]).contains("qemu"),
            containers: field(&server["environment"]["driver"]).contains("lxc"),
        })
    };
    Json(status.await.unwrap_or_else(|error| Status::Unavailable {
        error: error.message,
    }))
}

/// The app's page, for whatever path it's opened at. The build's URLs are relative, so it gets a
/// `<base>` at where the system serves the app (`X-Forwarded-Prefix`, e.g.
/// `/pkg/environment-incus`): they, and the app's own, then resolve from there and not from the
/// path, e.g. `/environments/<name>`.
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
        .route("/status", get(status))
        .merge(vms::router())
        .merge(snapshots::router());
    // The app's own API under /api (for its pages); the provider API (for the environment core)
    // at its own paths.
    let router = Router::new()
        .nest("/api", api)
        .merge(provider::router())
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
    // Where the entrypoint has incusd keep its state, in the package's data dir.
    let incus_dir = PathBuf::from(env::var_os("INCUS_DIR").unwrap_or_else(|| "/data/incus".into()));
    // Where QEMU serves the VMs' screens; the entrypoint makes it.
    let vnc_dir = PathBuf::from(
        env::var_os("VNC_DIR").unwrap_or_else(|| "/run/environment-incus/vnc".into()),
    );
    let state = AppState {
        incus: incus::Incus::new(incus_dir.join("unix.socket")),
        vms: Arc::new(vms::Vms::new(vnc_dir)),
        shells: Arc::default(),
        core: names::Core::from_env(),
    };
    state.shells.sweep();
    brx::start(state.incus.clone());
    tokio::spawn(vms::resume_desktops(state.clone()));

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
