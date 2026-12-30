mod keys;
mod provider;
mod settings;
#[cfg(test)]
mod tests;

use std::{env, sync::Arc};

use axum::Router;
use keys::Keys;
use settings::Settings;
use tracing_subscriber::EnvFilter;

struct Idp {
    settings: Settings,
    keys: Keys,
}

impl Idp {
    fn new(settings: Settings) -> Arc<Self> {
        Arc::new(Self {
            settings,
            keys: Keys::generate(),
        })
    }
}

fn app(idp: Arc<Idp>) -> Router {
    provider::router().with_state(idp)
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let settings =
        Settings::read(|name| env::var(name).ok()).unwrap_or_else(|problem| panic!("{problem}"));
    let listener = tokio::net::TcpListener::bind(settings.listen_addr)
        .await
        .expect("failed to bind listener");
    tracing::info!(
        page = settings.external_url,
        issuer = settings.issuer(),
        "mock identity provider listening"
    );
    axum::serve(listener, app(Idp::new(settings)))
        .await
        .expect("server error");
}
