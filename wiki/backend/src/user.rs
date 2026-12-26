//! Who is calling: the system's proxy names the signed-in user in `X-Brxsys-User` and
//! `X-Brxsys-Username`, and a calling package in `X-Brxsys-Source-Pkg`. A package acting for a user
//! (the agent's `brx_request` tool) comes with both, and may name its session in
//! `X-Brxsys-Session`. The wiki's own page comes with both too: as the user in this package.

use std::env;

use axum::{
    extract::FromRequestParts,
    http::{HeaderMap, request::Parts},
};

use crate::error::ApiError;

/// Anyone the system let through: a user, or a package on its own. Enough to read.
pub struct Reader;

/// The user making a change. A package without a user can't.
#[derive(Clone, Debug)]
pub struct Author {
    /// The system's user id.
    pub id: i64,
    pub name: String,
    /// The package acting for the user, unless it's the wiki's own page.
    pub package: Option<String>,
    /// That package's session, when it said.
    pub session: Option<i64>,
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty())
}

fn user_id(headers: &HeaderMap) -> Option<i64> {
    header(headers, "x-brxsys-user").and_then(|id| id.parse().ok())
}

impl<S: Send + Sync> FromRequestParts<S> for Reader {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, ApiError> {
        let headers = &parts.headers;
        if user_id(headers).is_some() || header(headers, "x-brxsys-source-pkg").is_some() {
            Ok(Self)
        } else {
            Err(ApiError::Unauthorized)
        }
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Author {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, ApiError> {
        Reader::from_request_parts(parts, state).await?;
        let headers = &parts.headers;
        let id = user_id(headers).ok_or_else(|| {
            ApiError::Forbidden("a change needs a user: a package on its own can only read".into())
        })?;
        let package = header(headers, "x-brxsys-source-pkg")
            .filter(|package| *package != own_name())
            .map(str::to_owned);
        let session = package.as_ref().and_then(|_| {
            header(headers, "x-brxsys-session")
                .and_then(|id| id.parse::<i64>().ok())
                .filter(|id| *id > 0)
        });
        Ok(Self {
            id,
            name: header(headers, "x-brxsys-username")
                .map_or_else(|| format!("user {id}"), str::to_owned),
            package,
            session,
        })
    }
}

/// This package's name where it's installed.
pub fn own_name() -> String {
    env::var("BRXSYS_PKG_NAME")
        .ok()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "wiki".into())
}
