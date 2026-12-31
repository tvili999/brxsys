//! A review provider with sample data, to try the `repos` viewer with and to copy when
//! writing a provider. It keeps nothing: a restart forgets the connected accounts.

mod api;
mod diff;
mod graph;
mod merging;
mod pages;
mod projects;
mod reviews;
mod samples;
mod system;
mod user;

#[cfg(test)]
mod tests;

use std::{env, net::SocketAddr};

use axum::Router;
use tower_http::trace::TraceLayer;
use tracing_subscriber::EnvFilter;

fn app() -> Router {
    api::router()
        .merge(pages::router())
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
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("failed to bind listener");
    tracing::info!(%addr, "listening");
    tokio::spawn(system::register_pages());

    axum::serve(listener, app())
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("server error");
}
