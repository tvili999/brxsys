use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;

use crate::auth::oidc::ProviderFailure;

/// Error type for API handlers, rendered as `{ "error": "..." }`.
/// Internal errors are logged and hidden from the client.
#[derive(Debug)]
pub enum ApiError {
    Unauthorized,
    InvalidCredentials,
    /// Authenticated, but not as the kind of caller this needs.
    Forbidden(String),
    NotFound,
    BadRequest(String),
    Conflict(String),
    /// The request body is over a limit.
    TooLarge(String),
    /// Over a rate limit.
    TooManyRequests(String),
    /// The package requests permissions the caller didn't grant.
    PermissionsRequired(Vec<String>),
    ProviderLogin(ProviderFailure),
    Internal(String),
}

impl ApiError {
    pub fn internal(err: impl std::fmt::Display) -> Self {
        Self::Internal(err.to_string())
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(err: sqlx::Error) -> Self {
        Self::internal(err)
    }
}

impl From<bollard::errors::Error> for ApiError {
    fn from(err: bollard::errors::Error) -> Self {
        Self::internal(format!("docker: {err}"))
    }
}

impl From<std::io::Error> for ApiError {
    fn from(err: std::io::Error) -> Self {
        Self::internal(err)
    }
}

impl From<ProviderFailure> for ApiError {
    fn from(failure: ProviderFailure) -> Self {
        Self::ProviderLogin(failure)
    }
}

#[derive(Serialize)]
struct ErrorBody {
    error: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    permissions: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    failure: Option<ProviderFailure>,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let failure = match self {
            Self::ProviderLogin(failure) => Some(failure),
            _ => None,
        };
        let (status, error, permissions) = match self {
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, "unauthorized".into(), None),
            Self::InvalidCredentials => (
                StatusCode::UNAUTHORIZED,
                "invalid username or password".into(),
                None,
            ),
            Self::Forbidden(message) => (StatusCode::FORBIDDEN, message, None),
            Self::NotFound => (StatusCode::NOT_FOUND, "not found".into(), None),
            Self::BadRequest(message) => (StatusCode::BAD_REQUEST, message, None),
            Self::Conflict(message) => (StatusCode::CONFLICT, message, None),
            Self::TooLarge(message) => (StatusCode::PAYLOAD_TOO_LARGE, message, None),
            Self::TooManyRequests(message) => (StatusCode::TOO_MANY_REQUESTS, message, None),
            Self::PermissionsRequired(permissions) => (
                StatusCode::FORBIDDEN,
                "the package requests permissions that were not granted".into(),
                Some(permissions),
            ),
            Self::ProviderLogin(failure) => (failure.status(), failure.message().into(), None),
            Self::Internal(err) => {
                tracing::error!(%err, "internal error");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal error".into(),
                    None,
                )
            }
        };
        let body = ErrorBody {
            error,
            permissions,
            failure,
        };
        (status, Json(body)).into_response()
    }
}
