//! Who is calling: the system's proxy names the signed-in user in `X-Brxsys-User`. A package's call
//! made for a user (marked `X-Brxsys-For-User`, e.g. the agent's from a session) is the package's,
//! not the user's: starting sessions is for the user in person, on the page.

use axum::{extract::FromRequestParts, http::request::Parts};

use crate::error::ApiError;

/// Set by the system on a package's call made for a user.
const MADE_FOR_USER: &str = "x-brxsys-for-user";

/// The signed-in user's id.
#[derive(Clone, Copy)]
pub struct User(pub i64);

impl<S: Send + Sync> FromRequestParts<S> for User {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, ApiError> {
        if parts.headers.contains_key(MADE_FOR_USER) {
            return Err(ApiError::MadeForUser);
        }
        parts
            .headers
            .get("x-brxsys-user")
            .and_then(|value| value.to_str().ok())
            .and_then(|id| id.parse().ok())
            .map(Self)
            .ok_or(ApiError::Unauthorized)
    }
}
