mod failure;
mod id_token;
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
        HeaderMap, StatusCode,
        header::{ORIGIN, SET_COOKIE},
    },
    response::{AppendHeaders, IntoResponse},
    routing::{get, post},
};
use pending::PendingLogin;
use reqwest::Url;
use serde::{Deserialize, Serialize};

pub use failure::ProviderFailure;
pub use provider::{Provider, TIME_LIMIT};
pub use service::Oidc;
pub use settings::Settings;

use crate::error::ApiError;

pub fn router() -> Router<Oidc> {
    Router::new()
        .route("/options", get(options))
        .route("/oidc/login", post(start_login))
        .route("/oidc/finish", post(finish))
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

#[derive(Deserialize)]
struct Returned {
    code: String,
    state: String,
}

async fn finish(
    State(oidc): State<Oidc>,
    headers: HeaderMap,
    Json(returned): Json<Returned>,
) -> Result<StatusCode, ApiError> {
    let provider = oidc.provider()?;
    let pending = PendingLogin::of_browser(&headers, oidc.jwt())
        .filter(|pending| pending.state == returned.state)
        .filter(|pending| pending.issuer == provider.settings.issuer)
        .ok_or(ProviderFailure::Expired)?;
    let identity = provider.finish(&pending, &returned.code).await?;
    Err(oidc.log_in(&identity).into())
}
