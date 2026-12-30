mod arrivals;
mod claims;
mod codes;
mod control;
mod failures;
mod keys;
mod page;
mod people;
mod provider;
pub mod settings;
#[cfg(test)]
mod tests;

use std::{
    env,
    sync::{Arc, Mutex},
};

use arrivals::Arrivals;
use axum::Router;
use codes::Codes;
use failures::Failures;
use keys::Keys;
use settings::Settings;
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

struct Idp {
    settings: Settings,
    keys: Keys,
    codes: Mutex<Codes>,
    failures: Mutex<Failures>,
    arrivals: Mutex<Arrivals>,
}

impl Idp {
    fn new(settings: Settings) -> Arc<Self> {
        Arc::new(Self {
            settings,
            keys: Keys::generate(),
            codes: Mutex::default(),
            failures: Mutex::default(),
            arrivals: Mutex::default(),
        })
    }
}

fn app(idp: Arc<Idp>) -> Router {
    provider::router(&idp)
        .merge(control::router())
        .merge(page::router())
        .with_state(idp)
}

fn random_text() -> String {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).expect("the system has no randomness");
    URL_SAFE_NO_PAD.encode(bytes)
}

pub async fn serve(listener: TcpListener, settings: Settings) {
    axum::serve(listener, app(Idp::new(settings)))
        .await
        .expect("server error");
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
    let listener = TcpListener::bind(settings.listen_addr)
        .await
        .expect("failed to bind listener");
    tracing::info!(
        page = settings.external_url,
        issuer = settings.issuer(),
        "mock identity provider listening"
    );
    serve(listener, settings).await;
}
