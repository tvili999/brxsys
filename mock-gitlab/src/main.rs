//! Runs the mock on its own. See README.md.

use std::{env, net::SocketAddr};

use brxsys_mock_gitlab::{DEFAULT_URL, router};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let addr: SocketAddr = env::var("LISTEN_ADDR")
        .unwrap_or_else(|_| "0.0.0.0:8929".into())
        .parse()
        .expect("LISTEN_ADDR must be a valid socket address");
    let url = env::var("EXTERNAL_URL").unwrap_or_else(|_| DEFAULT_URL.into());

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("failed to bind listener");
    tracing::info!(%addr, url, "listening");

    // Not a graceful shutdown: a request that's never answered would hold it up.
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("failed to install SIGTERM handler");
    tokio::select! {
        served = axum::serve(listener, router(&url)) => served.expect("server error"),
        _ = tokio::signal::ctrl_c() => {},
        _ = term.recv() => {},
    }
}
