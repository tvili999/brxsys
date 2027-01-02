//! Who is calling, as the system's proxy says: the signed-in user in `X-Brxsys-User`, and the
//! package a call comes from in `X-Brxsys-Source-Pkg`. A package's call made for a user (marked
//! `X-Brxsys-For-User`) is the package's, not the user's.

use axum::{extract::FromRequestParts, http::request::Parts};

use crate::error::ApiError;

const USER: &str = "x-brxsys-user";
const SOURCE_PACKAGE: &str = "x-brxsys-source-pkg";
/// Set by the system on a package's call made for a user.
const MADE_FOR_USER: &str = "x-brxsys-for-user";

/// The signed-in user in person: the page's calls. A UI is only theirs to see.
#[derive(Clone, Copy)]
pub struct User(pub i64);

impl<S: Send + Sync> FromRequestParts<S> for User {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, ApiError> {
        if parts.headers.contains_key(MADE_FOR_USER) {
            return Err(ApiError::Forbidden(
                "a package's call made for a user can't act as the user here",
            ));
        }
        parts
            .headers
            .get(USER)
            .and_then(|value| value.to_str().ok())
            .and_then(|id| id.parse().ok())
            .map(Self)
            .ok_or(ApiError::Unauthorized)
    }
}

/// A package's backend, such as the agent's. It says itself which user a UI is for, so a page or a
/// user's own call isn't one.
pub struct Backend;

impl<S: Send + Sync> FromRequestParts<S> for Backend {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, ApiError> {
        let headers = &parts.headers;
        let in_person = headers.contains_key(USER) && !headers.contains_key(MADE_FOR_USER);
        if in_person || !headers.contains_key(SOURCE_PACKAGE) {
            return Err(ApiError::Forbidden("only the agent can make a UI"));
        }
        Ok(Self)
    }
}
