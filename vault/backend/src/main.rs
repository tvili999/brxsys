mod crypto;
mod entries;
mod error;
mod folder_name;
mod folders;
mod folders_api;
mod patch;
mod request;
mod setup_key_input;
mod show;
mod skills;
mod spa;
mod store;
mod system;
mod temporary;
mod temporary_api;
#[cfg(test)]
mod test_api;
mod totp;
#[cfg(test)]
mod totp_tests;
mod uis;
#[cfg(test)]
mod unknown_kinds_tests;
mod user;
mod v1;

use std::{env, net::SocketAddr, path::PathBuf, sync::Arc, time::Duration};

use axum::{
    Json, Router,
    http::{HeaderValue, header::CACHE_CONTROL},
    middleware::map_response,
    response::Response,
    routing::get,
};
use serde::Serialize;
use tower_http::trace::TraceLayer;
use tracing_subscriber::EnvFilter;

/// How often expired temporary entries are deleted. They can't be read in the meantime.
const CLEAN_UP_EVERY: Duration = Duration::from_secs(5 * 60);

#[derive(Clone)]
pub struct AppState {
    /// Why it isn't there, when it couldn't be opened: the API says so on every call.
    pub store: Result<Arc<store::Store>, String>,
    pub own_package: Option<String>,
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

/// Answers of the API have secrets' values, which no cache should keep.
async fn no_store(mut response: Response) -> Response {
    let value = HeaderValue::from_static("no-store");
    response.headers_mut().insert(CACHE_CONTROL, value);
    response
}

fn app(state: AppState, static_dir: Option<PathBuf>) -> Router {
    let api = Router::new()
        .route("/health", get(health))
        .merge(entries::router())
        .merge(folders_api::router())
        .merge(temporary_api::router())
        .merge(v1::router())
        .merge(show::api_router())
        .merge(request::api_router())
        .layer(map_response(no_store));
    // The app's own API under /api; the skills and UIs (for the agent) at their own paths.
    let router = Router::new()
        .nest("/api", api)
        .merge(skills::router())
        .merge(uis::router())
        .with_state(state);

    // In dev, Vite serves the frontend and proxies /api here.
    let router = match static_dir {
        Some(dir) => router.fallback_service(spa::router(&dir)),
        None => router,
    };

    router.layer(TraceLayer::new_for_http())
}

/// Opening the store cleaned up already, so the first is after a while.
async fn clean_up(store: Arc<store::Store>) {
    loop {
        tokio::time::sleep(CLEAN_UP_EVERY).await;
        store.temporary.clean_up().await;
    }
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
    // The app runs without it, so the page can say what's wrong.
    let store = store::Store::open(&data_dir).await.map(Arc::new);
    match &store {
        Ok(store) => {
            tokio::spawn(clean_up(store.clone()));
        }
        Err(err) => tracing::error!(%err, "the vault isn't available"),
    }

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("failed to bind listener");
    tracing::info!(%addr, ?static_dir, "listening");
    tokio::spawn(system::register_pages());

    let state = AppState {
        store,
        own_package: system::own_package(),
    };
    axum::serve(listener, app(state, static_dir))
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("server error");
}
