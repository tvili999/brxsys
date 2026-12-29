//! Who is calling: the system's proxy names the signed-in user in `X-Brxsys-User` and
//! `X-Brxsys-Username`, and a calling package in `X-Brxsys-Source-Pkg`. A package without a user
//! (e.g. a VM, with its environment provider's token) acts as itself.

use axum::{extract::FromRequestParts, http::request::Parts};

use crate::error::ApiError;

/// The caller: who started a run, which its script is told in `BRX_USER_ID` and `BRX_USERNAME`.
#[derive(Clone, Debug)]
pub struct User {
    /// The system's user id; none for a package acting as itself.
    pub id: Option<i64>,
    pub name: String,
}

impl User {
    pub fn new(id: Option<i64>, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
        }
    }
}

impl<S: Send + Sync> FromRequestParts<S> for User {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, ApiError> {
        let header = |name: &str| {
            parts
                .headers
                .get(name)
                .and_then(|value| value.to_str().ok())
                .filter(|value| !value.is_empty())
        };
        if let Some(id) = header("x-brxsys-user").and_then(|id| id.parse::<i64>().ok()) {
            let name =
                header("x-brxsys-username").map_or_else(|| format!("user {id}"), str::to_owned);
            return Ok(Self::new(Some(id), name));
        }
        let package = header("x-brxsys-source-pkg").ok_or(ApiError::Unauthorized)?;
        Ok(Self::new(None, package))
    }
}
