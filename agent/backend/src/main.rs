mod agents;
mod attachments;
mod automations;
mod brx;
mod db;
mod drafts;
mod error;
mod files;
mod folders;
mod folds;
mod images;
mod package_skills;
mod own_voice;
mod patch;
mod providers;
mod queue;
mod router;
mod routes;
mod runs;
mod sessions;
mod settings;
mod shared;
mod skills;
mod sounds;
mod spa;
mod stt;
mod system;
mod system_api;
mod tools;
mod transcripts;
mod tts;
mod uis;
mod user;
mod voice;

use std::{env, net::SocketAddr, path::PathBuf, sync::Arc, time::Duration};

use axum::{Json, Router, response::Redirect, routing::get};
use serde::Serialize;
use sqlx::SqlitePool;
use tower_http::trace::TraceLayer;
use tracing_subscriber::EnvFilter;

#[derive(Clone)]
pub struct AppState {
    pub db: SqlitePool,
    pub providers: providers::Providers,
    pub tools: tools::Tools,
    pub runs: Arc<runs::Runs>,
}

impl AppState {
    pub fn run_context(&self) -> runs::Context {
        runs::Context {
            db: self.db.clone(),
            providers: self.providers.clone(),
            tools: self.tools.clone(),
            runs: self.runs.clone(),
        }
    }
}

/// The app around a run, for what it starts when it ends (see `queue.rs`).
impl From<runs::Context> for AppState {
    fn from(context: runs::Context) -> Self {
        Self {
            db: context.db,
            providers: context.providers,
            tools: context.tools,
            runs: context.runs,
        }
    }
}

/// How often the temporary sessions inactive for too long are deleted.
const CLEANUP_EVERY: Duration = Duration::from_secs(60 * 60);

/// Deletes the expired temporary sessions at start, then every [`CLEANUP_EVERY`].
async fn clean_up_sessions(state: AppState) {
    let mut interval = tokio::time::interval(CLEANUP_EVERY);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        interval.tick().await;
        match sessions::remove_expired(&state).await {
            Ok(0) => {}
            Ok(removed) => {
                tracing::info!(removed, "deleted temporary sessions inactive for too long")
            }
            Err(err) => tracing::error!(?err, "couldn't delete the expired temporary sessions"),
        }
    }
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

/// The embeddable session page is `/embed#<id>`, beside `/api` like the other pages, as the
/// frontend's URLs are relative to it. `/embed/#<id>` goes there: the browser keeps the hash.
async fn embed_redirect() -> Redirect {
    Redirect::temporary("../embed")
}

fn app(state: AppState, static_dir: Option<PathBuf>) -> Router {
    let api = Router::new()
        .route("/health", get(health))
        .merge(folders::router())
        .merge(folds::page::router())
        .merge(sessions::router())
        .merge(queue::router())
        .merge(drafts::router())
        .merge(own_voice::router())
        .merge(providers::router())
        .merge(routes::router())
        .merge(router::router())
        .merge(automations::router())
        .merge(settings::router())
        .merge(sounds::router())
        .merge(stt::router())
        .merge(tts::router())
        .merge(uis::router())
        .merge(voice::router())
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            user::remember_username,
        ))
        .with_state(state);
    // The skills it serves to agents are at the app's root, beside `/api` (see
    // `brxsys-tool-api`).
    let router = Router::new()
        .nest("/api", api)
        .merge(package_skills::router());

    // In dev, Vite serves the frontend and proxies /api here.
    let router = match static_dir {
        Some(dir) => router
            .route("/embed/", get(embed_redirect))
            .fallback_service(spa::router(&dir)),
        None => router,
    };

    router
        .layer(axum::middleware::from_fn(brx::refuse_own_calls))
        .layer(TraceLayer::new_for_http())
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
    let shared_dir = PathBuf::from(env::var_os("SHARED_DIR").unwrap_or_else(|| "/shared".into()));

    let shared = shared::Shared::new(shared_dir);
    let skills = skills::Skills::new(shared.clone());
    skills.install();

    let db = db::open(&data_dir.join("state.db"))
        .await
        .expect("failed to open the database");
    sessions::mark_cut_off(&db)
        .await
        .expect("failed to mark the runs a restart cut off");
    voice::mark_cut_off(&db)
        .await
        .expect("failed to mark the voice calls a restart cut off");

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("failed to bind listener");
    tracing::info!(%addr, ?static_dir, "listening");
    tokio::spawn(system::register_pages());

    let system_api = system_api::SystemApi::from_env();
    let providers = providers::Providers::new(system_api.clone(), db.clone());
    let state = AppState {
        db: db.clone(),
        providers: providers.clone(),
        tools: tools::Tools::new(db, system_api, providers, shared, skills),
        runs: Arc::default(),
    };
    tokio::spawn(clean_up_sessions(state.clone()));
    axum::serve(listener, app(state, static_dir))
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("server error");
}

#[cfg(test)]
mod tests {
    use axum::{
        body::{Body, to_bytes},
        http::{Request, StatusCode, header::LOCATION},
    };
    use tower::ServiceExt;

    use super::*;
    use crate::automations::tests::Agent;

    async fn get(router: &Router, path: &str) -> (StatusCode, Option<String>, String) {
        let response = router
            .clone()
            .oneshot(Request::get(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let location = response
            .headers()
            .get(LOCATION)
            .map(|value| value.to_str().unwrap().to_owned());
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, location, String::from_utf8_lossy(&body).into_owned())
    }

    #[tokio::test]
    async fn the_embed_page_is_served_beside_the_api() {
        let agent = Agent::new().await;
        let dist = tempfile::tempdir().unwrap();
        std::fs::write(dist.path().join("index.html"), "<html>page</html>").unwrap();
        let router = app(agent.state.clone(), Some(dist.path().to_owned()));

        let (status, _, body) = get(&router, "/embed").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, "<html>page</html>");

        // With a slash, its relative URLs (assets, `api/`) would be under `/embed/`: it goes to
        // the page beside the API, relative to wherever the system serves the app.
        let (status, location, _) = get(&router, "/embed/").await;
        assert_eq!(status, StatusCode::TEMPORARY_REDIRECT);
        assert_eq!(location.as_deref(), Some("../embed"));
    }
}
