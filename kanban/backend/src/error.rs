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
    /// The call carries no user and no package: it didn't come through the system's proxy.
    Unauthorized,
    /// A package called as itself, where only a user can.
    UserRequired,
    /// The caller may not do it, e.g. report a step without its token.
    Forbidden(String),
    NotFound,
    BadRequest(String),
    /// The request is fine, but the state of things doesn't allow it, e.g. deleting a column that
    /// still has tasks.
    Conflict(String),
    /// The upload is larger than the kanban takes.
    TooLarge(String),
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

impl From<std::io::Error> for ApiError {
    fn from(err: std::io::Error) -> Self {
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
                "a signed-in user or a package is required".into(),
            ),
            Self::UserRequired => (
                StatusCode::UNAUTHORIZED,
                "a signed-in user is required".into(),
            ),
            Self::Forbidden(message) => (StatusCode::FORBIDDEN, message),
            Self::NotFound => (StatusCode::NOT_FOUND, "not found".into()),
            Self::BadRequest(message) => (StatusCode::BAD_REQUEST, message),
            Self::Conflict(message) => (StatusCode::CONFLICT, message),
            Self::TooLarge(message) => (StatusCode::PAYLOAD_TOO_LARGE, message),
            Self::Internal(err) => {
                tracing::error!(%err, "internal error");
                (StatusCode::INTERNAL_SERVER_ERROR, "internal error".into())
            }
        };
        (status, Json(ErrorBody { error })).into_response()
    }
}

/// A name: trimmed, 1 to `max` characters on one line.
pub fn line(what: &str, value: &str, max: usize) -> Result<String, ApiError> {
    let value = value.trim();
    if value.is_empty() {
        return Err(ApiError::BadRequest(format!("the {what} can't be empty")));
    }
    if value.chars().count() > max || value.chars().any(char::is_control) {
        return Err(ApiError::BadRequest(format!(
            "the {what} must be at most {max} characters on one line"
        )));
    }
    Ok(value.to_owned())
}

/// Free text, such as a description: at most `max` characters.
pub fn text(what: &str, value: &str, max: usize) -> Result<(), ApiError> {
    if value.chars().count() > max {
        return Err(ApiError::BadRequest(format!(
            "the {what} can be at most {max} characters"
        )));
    }
    Ok(())
}

/// The colours a board or task type can have: the ui-kit's tones.
pub fn tone(value: &str) -> Result<String, ApiError> {
    const TONES: &[&str] = &["accent", "blue", "peach", "green", "rose", "neutral"];
    if TONES.contains(&value) {
        Ok(value.to_owned())
    } else {
        Err(ApiError::BadRequest(format!(
            "the colour must be one of {}",
            TONES.join(", ")
        )))
    }
}
