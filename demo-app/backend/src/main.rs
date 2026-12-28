mod spa;
mod system;
mod task_view;
mod ui;

use std::{env, net::SocketAddr, path::PathBuf};

use axum::{Json, Router, http::HeaderMap, routing::get};
use serde::Serialize;
use tower_http::trace::TraceLayer;
use tracing_subscriber::EnvFilter;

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
struct User {
    id: i64,
    username: String,
}

#[derive(Serialize)]
struct Me {
    /// The signed-in user, when the call carries their token.
    user: Option<User>,
    /// The package the call comes from: this one for its own page.
    source_package: Option<String>,
}

/// Who is calling, as the system's proxy says in the `X-Brxsys-*` headers.
async fn me(headers: HeaderMap) -> Json<Me> {
    let header = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());
    let user = header("x-brxsys-user")
        .and_then(|id| id.parse().ok())
        .zip(header("x-brxsys-username"))
        .map(|(id, username)| User {
            id,
            username: username.to_owned(),
        });
    Json(Me {
        user,
        source_package: header("x-brxsys-source-pkg").map(str::to_owned),
    })
}

fn app(static_dir: Option<PathBuf>) -> Router {
    let api = Router::new()
        .route("/health", get(health))
        .route("/me", get(me));
    let router = Router::new()
        .nest("/api", api)
        .merge(ui::router())
        .merge(task_view::router());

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

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("failed to bind listener");
    tracing::info!(%addr, ?static_dir, "listening");
    tokio::spawn(system::register_pages());

    axum::serve(listener, app(static_dir))
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("server error");
}
