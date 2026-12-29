//! Who is calling: the system's proxy names the signed-in user in `X-Brxsys-User` and
//! `X-Brxsys-Username`, and a calling package in `X-Brxsys-Source-Pkg`. A package without a user
//! (e.g. a VM, with its environment provider's token) acts as itself. A package acting for a user
//! (the agent's `brx_request` tool) comes with both, and may name its session in
//! `X-Brxsys-Session`.

use axum::{extract::FromRequestParts, http::request::Parts};

use crate::error::ApiError;

/// The caller. The board is shared, so who it is only says who did what, and whose agent
/// sessions the automations a user sets off run in.
#[derive(Clone, Debug)]
pub struct User {
    /// The system's user id; none for a package acting as itself.
    pub id: Option<i64>,
    pub name: String,
    /// The package's session that acted, e.g. `agent` and its session's id, when it said.
    pub via: Option<Via>,
}

#[derive(Clone, Debug)]
pub struct Via {
    pub package: String,
    pub session: i64,
}

impl User {
    /// A user or a package, acting on its own.
    pub fn new(id: Option<i64>, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            via: None,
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
        let package = header("x-brxsys-source-pkg");
        let via = package
            .zip(
                header("x-brxsys-session")
                    .and_then(|id| id.parse::<i64>().ok())
                    .filter(|id| *id > 0),
            )
            .map(|(package, session)| Via {
                package: package.to_owned(),
                session,
            });
        if let Some(id) = header("x-brxsys-user").and_then(|id| id.parse::<i64>().ok()) {
            let name =
                header("x-brxsys-username").map_or_else(|| format!("user {id}"), str::to_owned);
            return Ok(Self {
                id: Some(id),
                name,
                via,
            });
        }
        let package = package.ok_or(ApiError::Unauthorized)?;
        Ok(Self {
            id: None,
            name: package.to_owned(),
            via,
        })
    }
}
