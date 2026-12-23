//! Serves the test provider (see `provider.rs`), to try the core against without a real one:
//! `cargo run --example test-provider`, then make it a package or a dev tunnel with the label
//! `brxsys.environment-provider: "1"`. It starts with two environments: `test-1`, and
//! `test-desktop` with a (pretend) screen.
//!
//! LISTEN_ADDR is where it listens (`0.0.0.0:8081` by default). With ENVIRONMENT_CORE_URL (the
//! core's names endpoint, e.g. `http://system/pkg/environment/env/v1/names`) and BRXSYS_TOKEN set,
//! its create form checks names with the core.

// The core's tests use more of it (e.g. to look at files).
#[allow(dead_code)]
mod provider;

use std::{env, net::SocketAddr};

use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();
    let _ = rustls::crypto::ring::default_provider().install_default();

    let addr: SocketAddr = env::var("LISTEN_ADDR")
        .unwrap_or_else(|_| "0.0.0.0:8081".into())
        .parse()
        .expect("LISTEN_ADDR must be a valid socket address");
    let var = |name| {
        env::var(name)
            .ok()
            .filter(|value: &String| !value.is_empty())
    };
    let mut provider = provider::TestProvider::new("Test", &["test-1", "test-desktop"]);
    provider.set_desktop("test-desktop", true);
    if let Some((url, token)) = var("ENVIRONMENT_CORE_URL").zip(var("BRXSYS_TOKEN")) {
        provider = provider.with_core(&url, &token);
    }

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("failed to bind listener");
    tracing::info!(%addr, "test provider listening");
    axum::serve(listener, provider.router())
        .await
        .expect("server error");
}
