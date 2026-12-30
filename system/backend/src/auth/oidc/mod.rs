mod service;
mod settings;
#[cfg(test)]
mod tests;

use axum::{Json, Router, extract::State, routing::get};
use serde::Serialize;

pub use service::Oidc;
pub use settings::Settings;

pub fn router() -> Router<Oidc> {
    Router::new().route("/options", get(options))
}

#[derive(Serialize)]
struct ProviderView {
    name: String,
}

impl ProviderView {
    fn of(oidc: &Oidc) -> Option<Self> {
        let name = oidc.provider_name()?.to_owned();
        Some(Self { name })
    }
}

#[derive(Serialize)]
struct LoginOptions {
    password_login: bool,
    provider: Option<ProviderView>,
}

async fn options(State(oidc): State<Oidc>) -> Json<LoginOptions> {
    Json(LoginOptions {
        password_login: true,
        provider: ProviderView::of(&oidc),
    })
}
