//! Who is calling. Only the signed-in user's own calls are answered: a call that a package makes for
//! a user could be an agent's (see the provider API's README).

use axum::{extract::FromRequestParts, http::StatusCode, http::request::Parts};
use brxsys_review_provider_api::{FOR_USER_HEADER, USER_HEADER};

use crate::error::Refusal;

/// The signed-in user's id.
#[derive(Clone, Copy)]
pub struct User(pub i64);

impl<S: Send + Sync> FromRequestParts<S> for User {
    type Rejection = Refusal;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Refusal> {
        if parts.headers.contains_key(FOR_USER_HEADER) {
            return Err(Refusal::new(
                StatusCode::FORBIDDEN,
                "Only people can use this, not a package for them.",
            ));
        }
        parts
            .headers
            .get(USER_HEADER)
            .and_then(|id| id.to_str().ok()?.parse().ok())
            .map(Self)
            .ok_or_else(|| Refusal::new(StatusCode::UNAUTHORIZED, "Nobody is signed in."))
    }
}
