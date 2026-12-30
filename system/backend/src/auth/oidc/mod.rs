mod failure;
mod pending;
mod provider;
mod service;
mod settings;
#[cfg(test)]
mod tests;

use axum::{
    Json, Router,
    extract::State,
    http::{
        HeaderMap,
        header::{ORIGIN, SET_COOKIE},
    },
    response::{AppendHeaders, IntoResponse},
    routing::{get, post},
};
use reqwest::Url;
use serde::Serialize;

pub use failure::ProviderFailure;
pub use provider::{Provider, TIME_LIMIT};
pub use service::Oidc;
pub use settings::Settings;

use crate::error::ApiError;

pub fn router() -> Router<Oidc> {
    Router::new()
        .route("/options", get(options))
        .route("/oidc/login", post(start_login))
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

#[derive(Serialize)]
struct Started {
    url: String,
}

async fn start_login(
    State(oidc): State<Oidc>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    let provider = oidc.provider()?;
    let (url, pending) = provider.begin(return_address(&headers)?).await?;
    let cookie = pending.cookie(oidc.jwt()).map_err(ApiError::internal)?;
    let started = Started { url: url.into() };
    Ok((AppendHeaders([(SET_COOKIE, cookie)]), Json(started)))
}

fn return_address(headers: &HeaderMap) -> Result<String, ApiError> {
    headers
        .get(ORIGIN)
        .and_then(|origin| Url::parse(origin.to_str().ok()?).ok())
        .filter(|origin| matches!(origin.scheme(), "http" | "https"))
        .map(|origin| format!("{}/login/callback", origin.origin().ascii_serialization()))
        .ok_or_else(|| ApiError::BadRequest("the request needs the Origin of its page".into()))
}
