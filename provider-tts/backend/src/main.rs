mod catalog;
mod engine;
mod error;
mod espeak;
mod piper;
mod spa;
mod speech;
mod store;
mod system;
#[cfg(test)]
mod tests;
mod voices;
mod worker;

use std::{env, net::SocketAddr, path::PathBuf, sync::Arc, time::Duration};

use axum::{Json, Router, routing::get};
use serde::Serialize;
use tower_http::trace::TraceLayer;
use tracing_subscriber::EnvFilter;

#[derive(Clone)]
pub struct AppState {
    pub store: Arc<store::Store>,
    pub worker: Arc<worker::Worker>,
}

/// How long a voice stays loaded after its last request.
const IDLE: Duration = Duration::from_secs(10 * 60);
/// The most threads a voice runs on, unless `TTS_THREADS` says otherwise.
const THREADS: usize = 4;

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
        .merge(voices::router());
    // The app's own API under /api; the provider API (for other packages) at its own paths.
    let router = Router::new()
        .nest("/api", api)
        .merge(speech::router())
        .with_state(state);

    // In dev, Vite serves the frontend and proxies /api here.
    let router = match static_dir {
        Some(dir) => router.fallback_service(spa::router(&dir)),
        None => router,
    };

    router.layer(TraceLayer::new_for_http())
}

/// Loads voices from the store.
fn loader(store: Arc<store::Store>, threads: usize) -> worker::Load {
    Box::new(move |spec| {
        if !store.is_ready(spec) {
            return Err(worker::Failure::NotReady);
        }
        let model = store.file(spec, &spec.model);
        let config = store.file(spec, &spec.config);
        match engine::PiperEngine::load(&model, &config, threads) {
            Ok(engine) => Ok(Box::new(engine)),
            // Removed meanwhile, with its files.
            Err(_) if !store.is_ready(spec) => Err(worker::Failure::NotReady),
            Err(error) => Err(worker::Failure::Broken(error)),
        }
    })
}

fn threads() -> usize {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    env::var("TTS_THREADS")
        .ok()
        .and_then(|threads| threads.parse().ok())
        .filter(|&threads| threads > 0)
        .unwrap_or(THREADS)
        .min(cores)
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
    // reqwest's TLS (for the downloads) needs a crypto provider; it's ring.
    let _ = rustls::crypto::ring::default_provider().install_default();

    let addr: SocketAddr = env::var("LISTEN_ADDR")
        .unwrap_or_else(|_| "0.0.0.0:8080".into())
        .parse()
        .expect("LISTEN_ADDR must be a valid socket address");
    let static_dir = env::var_os("STATIC_DIR").map(PathBuf::from);
    let data_dir = PathBuf::from(env::var_os("DATA_DIR").unwrap_or_else(|| "/data".into()));
    // HF_ENDPOINT, as Hugging Face's own tools call it, is for a mirror, or a stand-in in testing.
    let base_url = env::var("HF_ENDPOINT")
        .ok()
        .filter(|url| !url.is_empty())
        .unwrap_or_else(|| store::HUGGING_FACE.into());
    let store = store::Store::open(&data_dir, &base_url, &catalog::VOICES)
        .expect("failed to open the voices' folder");
    let threads = threads();
    let state = AppState {
        worker: worker::Worker::start(IDLE, loader(Arc::clone(&store), threads)),
        store,
    };

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("failed to bind listener");
    tracing::info!(%addr, ?static_dir, %base_url, threads, "listening");
    tokio::spawn(system::register_pages());

    axum::serve(listener, app(state, static_dir))
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("server error");
    // Leaves a running download's folder behind, by which the next start knows to say that it was
    // interrupted.
    std::process::exit(0);
}
