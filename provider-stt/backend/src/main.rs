mod catalog;
mod cutter;
mod engine;
mod error;
mod listen;
mod models;
mod one_voice;
mod spa;
mod store;
mod system;
#[cfg(test)]
mod tests;
mod worker;

use std::{env, net::SocketAddr, path::PathBuf, sync::Arc, time::Duration};

use axum::{Json, Router, routing::get};
use brxsys_stt_provider_api::SILENT_SECONDS;
use serde::Serialize;
use tokio::sync::Semaphore;
use tower_http::trace::TraceLayer;
use tracing_subscriber::EnvFilter;

#[derive(Clone)]
pub struct AppState {
    pub store: Arc<store::Store>,
    pub worker: Arc<worker::Worker>,
    pub detector: Arc<LoadDetector>,
    pub one_voice: Arc<LoadOneVoice>,
    /// How many more can be listened to.
    pub places: Arc<Semaphore>,
    /// How many of those for one voice only, which takes much more of the machine.
    pub voice_places: Arc<Semaphore>,
    /// How long a caller waits for a place before it's told that there's none.
    pub patience: Duration,
    /// How long a caller may send no audio.
    pub silent: Duration,
}

/// Makes a voice activity detector for one speaker. An error is a message for people.
type LoadDetector = dyn Fn(&'static catalog::Spec) -> Result<Box<dyn cutter::Detector>, String> + Send + Sync;

/// Makes what listens to one voice: with the recognizer's detector, the model for it, and the voice's
/// sample. An error is a message for people.
type LoadOneVoice = dyn Fn(&'static catalog::Spec, &'static catalog::Spec, &[i16]) -> Result<one_voice::Parts, String>
    + Send
    + Sync;

/// How long a model stays loaded after its last phrase, also while somebody is silent.
const IDLE: Duration = Duration::from_secs(10 * 60);
/// The most threads a model runs on, unless `STT_THREADS` says otherwise.
const THREADS: usize = 4;
/// How many can be listened to at once.
const LISTENERS: usize = 4;
const ONE_VOICE_LISTENERS: usize = 2;
const PATIENCE: Duration = Duration::from_secs(5);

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
        .merge(models::router());
    // The app's own API under /api; the provider API (for other packages) at its own paths.
    let router = Router::new()
        .nest("/api", api)
        .merge(listen::router())
        .with_state(state);

    // In dev, Vite serves the frontend and proxies /api here.
    let router = match static_dir {
        Some(dir) => router.fallback_service(spa::router(&dir)),
        None => router,
    };

    router.layer(TraceLayer::new_for_http())
}

/// Loads models from the store with sherpa-onnx.
fn loader(store: Arc<store::Store>, threads: usize) -> worker::Load {
    Box::new(move |spec| {
        if !store.is_ready(spec) {
            return Err(worker::Failure::NotReady);
        }
        engine::Transducer::load(&store, spec, threads)
            .map(|engine| Box::new(engine) as Box<dyn engine::Engine>)
            .map_err(worker::Failure::Broken)
    })
}

fn detector(store: Arc<store::Store>) -> Arc<LoadDetector> {
    Arc::new(move |spec| {
        engine::Silero::load(&store, spec)
            .map(|detector| Box::new(detector) as Box<dyn cutter::Detector>)
    })
}

fn one_voice(store: Arc<store::Store>) -> Arc<LoadOneVoice> {
    Arc::new(move |recognizer, spec, voice| {
        let samples: Vec<f32> = voice.iter().map(|&sample| cutter::from_16_bit(sample)).collect();
        Ok(one_voice::Parts {
            anybody: Box::new(engine::Silero::load(&store, recognizer)?),
            cleaned: Box::new(engine::Silero::load(&store, recognizer)?),
            isolator: Box::new(engine::VoxLock::load(&store, spec, voice)?),
            matcher: Box::new(engine::Speaker::load(&store, spec, &samples)?),
        })
    })
}

fn threads() -> usize {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    env::var("STT_THREADS")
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
    // For a mirror, or a stand-in in testing.
    let base_url = env::var("STT_MODELS_URL")
        .ok()
        .filter(|url| !url.is_empty())
        .unwrap_or_else(|| store::RELEASES.into());
    let store = store::Store::open(&data_dir, &base_url, &catalog::MODELS)
        .expect("failed to open the models' folder");
    let threads = threads();
    let state = AppState {
        worker: worker::Worker::start(IDLE, loader(Arc::clone(&store), threads)),
        detector: detector(Arc::clone(&store)),
        one_voice: one_voice(Arc::clone(&store)),
        places: Arc::new(Semaphore::new(LISTENERS)),
        voice_places: Arc::new(Semaphore::new(ONE_VOICE_LISTENERS)),
        patience: PATIENCE,
        silent: Duration::from_secs(SILENT_SECONDS),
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
