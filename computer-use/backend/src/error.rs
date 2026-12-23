use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;

/// Error type for API handlers, rendered as `{ "error": "..." }`.
/// Internal errors are logged and hidden from the client.
#[derive(Debug)]
pub enum ApiError {
    /// The call carries no user: the page was opened outside the system, or by a package's backend.
    Unauthorized,
    /// A package made the call for a user (the system marks it with `X-Brxsys-For-User`): it
    /// doesn't count as the user in person.
    MadeForUser,
    BadRequest(String),
    NotFound(String),
    /// A package this one needs (the agent) isn't there or failed, saying what.
    Unavailable(String),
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

#[derive(Serialize)]
struct ErrorBody {
    error: String,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, error) = match self {
            Self::Unauthorized => (
                StatusCode::UNAUTHORIZED,
                "a signed-in user is required".into(),
            ),
            Self::MadeForUser => (
                StatusCode::FORBIDDEN,
                "a package's call made for a user can't act as the user here".into(),
            ),
            Self::BadRequest(message) => (StatusCode::BAD_REQUEST, message),
            Self::NotFound(message) => (StatusCode::NOT_FOUND, message),
            Self::Unavailable(message) => (StatusCode::SERVICE_UNAVAILABLE, message),
            Self::Internal(err) => {
                tracing::error!(%err, "internal error");
                (StatusCode::INTERNAL_SERVER_ERROR, "internal error".into())
            }
        };
        (status, Json(ErrorBody { error })).into_response()
    }
}
