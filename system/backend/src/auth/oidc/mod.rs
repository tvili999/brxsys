mod connected_accounts;
mod failure;
mod id_token;
mod pending;
mod provider;
mod service;
mod settings;
#[cfg(test)]
mod tests;
mod username;

use axum::{
    Json, Router,
    extract::State,
    http::{
        HeaderMap, StatusCode,
        header::{ORIGIN, SET_COOKIE},
    },
    response::{AppendHeaders, IntoResponse},
    routing::{delete, get, post},
};
use pending::PendingLogin;
use reqwest::Url;
use serde::{Deserialize, Serialize};
use service::Connection;

pub use failure::ProviderFailure;
pub use provider::{Provider, TIME_LIMIT};
pub use service::Oidc;
pub use settings::Settings;

use super::{AuthState, AuthUser, LoginResponse, ShellUser};
use crate::{error::ApiError, users};

pub fn router() -> Router<Oidc> {
    Router::new()
        .route("/options", get(options))
        .route("/account", get(account))
        .route("/account/connection", delete(disconnect))
        .route("/oidc/login", post(start_login))
        .route("/oidc/connect", post(start_connecting))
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

async fn options(State(oidc): State<Oidc>) -> Result<Json<LoginOptions>, ApiError> {
    Ok(Json(LoginOptions {
        password_login: !oidc.is_password_login_off().await?,
        provider: ProviderView::of(&oidc),
    }))
}

#[derive(Serialize)]
struct AccountView {
    username: String,
    provider: Option<ProviderView>,
    connection: Option<Connection>,
    password_login_off_waits_for: Option<String>,
}

async fn account(user: AuthUser, State(oidc): State<Oidc>) -> Result<Json<AccountView>, ApiError> {
    let user = users::find_by_id(oidc.db(), user.id)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    Ok(Json(AccountView {
        connection: oidc.connection(&user).await?,
        password_login_off_waits_for: oidc
            .password_login_off_waits_for()
            .await?
            .map(str::to_owned),
        provider: ProviderView::of(&oidc),
        username: user.username,
    }))
}

async fn disconnect(
    ShellUser(user): ShellUser,
    State(oidc): State<Oidc>,
) -> Result<StatusCode, ApiError> {
    oidc.disconnect(user.id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn start_login(
    State(oidc): State<Oidc>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    start(&oidc, &headers, None).await
}

async fn start_connecting(
    ShellUser(user): ShellUser,
    State(oidc): State<Oidc>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
    start(&oidc, &headers, Some(user.id)).await
}

#[derive(Serialize)]
struct Started {
    url: String,
}

async fn start(
    oidc: &Oidc,
    headers: &HeaderMap,
    connects_user: Option<i64>,
) -> Result<impl IntoResponse + use<>, ApiError> {
    let provider = oidc.provider()?;
    let return_address = return_address(headers)?;
    let (url, pending) = provider.begin(return_address, connects_user).await?;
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

#[derive(Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
enum Finished {
    LoggedIn(LoginResponse),
    Connected,
}

async fn finish(
    State(oidc): State<Oidc>,
    headers: HeaderMap,
    Json(returned): Json<Returned>,
) -> Result<impl IntoResponse, ApiError> {
    let provider = oidc.provider()?;
    let pending = PendingLogin::of_browser(&headers, oidc.jwt())
        .filter(|pending| pending.state == returned.state)
        .filter(|pending| pending.issuer == provider.settings.issuer)
        .ok_or(ProviderFailure::Expired)?;
    if let Some(user_id) = pending.connects_user {
        check_still_signed_in(&oidc, &headers, user_id).await?;
    }
    let identity = provider.finish(&pending, &returned.code).await?;
    let finished = match pending.connects_user {
        Some(user_id) => {
            oidc.connect(user_id, &identity).await?;
            Finished::Connected
        }
        None => {
            let user = oidc.log_in(&identity).await?;
            Finished::LoggedIn(LoginResponse::new(oidc.jwt(), user)?)
        }
    };
    let cookie = pending.removed_cookie();
    Ok((AppendHeaders([(SET_COOKIE, cookie)]), Json(finished)))
}

async fn check_still_signed_in(
    oidc: &Oidc,
    headers: &HeaderMap,
    user_id: i64,
) -> Result<(), ApiError> {
    match ShellUser::authenticate(headers, oidc).await {
        Ok(ShellUser(user)) if user.id == user_id => Ok(()),
        Ok(_) | Err(ApiError::Unauthorized) => Err(ProviderFailure::Expired.into()),
        Err(err) => Err(err),
    }
}
