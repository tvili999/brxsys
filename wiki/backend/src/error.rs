use axum::{
    Json,
    extract::{FromRequest, FromRequestParts, Request, rejection::JsonRejection},
    http::{StatusCode, request::Parts},
    response::{IntoResponse, Response},
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::json;

use crate::pages::Page;

/// Error type for API handlers, rendered as `{ "error": "..." }`.
/// Internal errors are logged and hidden from the client.
#[derive(Debug)]
pub enum ApiError {
    /// The call carries no user and no package: it didn't come through the system's proxy.
    Unauthorized,
    Forbidden(String),
    NotFound,
    /// The path is there, but not for this method.
    MethodNotAllowed,
    /// The page was deleted, itself or with the page it's under. A `404` that says so, and names
    /// the page to restore.
    Deleted {
        page: i64,
        with: i64,
    },
    BadRequest(String),
    /// The request is fine, but the state of things doesn't allow it.
    Conflict(String),
    /// The page changed since the version a save is based on: a `409` with the page as it is now
    /// in `current`.
    Stale(Box<Page>),
    /// The body is larger than the wiki takes.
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
            Self::Forbidden(message) => (StatusCode::FORBIDDEN, message),
            Self::NotFound => (StatusCode::NOT_FOUND, "not found".into()),
            Self::MethodNotAllowed => (
                StatusCode::METHOD_NOT_ALLOWED,
                "this path doesn't take that method".into(),
            ),
            Self::Deleted { page, with } => {
                let error = if page == with {
                    format!("page {page} was deleted")
                } else {
                    format!("page {page} was deleted with page {with}, which it's under")
                };
                (StatusCode::NOT_FOUND, error)
            }
            Self::BadRequest(message) => (StatusCode::BAD_REQUEST, message),
            Self::Conflict(message) => (StatusCode::CONFLICT, message),
            Self::Stale(current) => {
                let error = format!(
                    "the page changed since: it's at version {} now, by {}",
                    current.version, current.updated_by
                );
                return (
                    StatusCode::CONFLICT,
                    Json(json!({ "error": error, "current": current })),
                )
                    .into_response();
            }
            Self::TooLarge(message) => (StatusCode::PAYLOAD_TOO_LARGE, message),
            Self::Internal(err) => {
                tracing::error!(%err, "internal error");
                (StatusCode::INTERNAL_SERVER_ERROR, "internal error".into())
            }
        };
        (status, Json(ErrorBody { error })).into_response()
    }
}

/// A JSON body, whose errors are like the API's others rather than axum's plain text.
pub struct Body<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned> FromRequest<S> for Body<T> {
    type Rejection = ApiError;

    async fn from_request(request: Request, state: &S) -> Result<Self, ApiError> {
        match Json::from_request(request, state).await {
            Ok(Json(body)) => Ok(Self(body)),
            Err(JsonRejection::BytesRejection(err))
                if err.status() == StatusCode::PAYLOAD_TOO_LARGE =>
            {
                Err(ApiError::TooLarge("the request is too large".into()))
            }
            Err(err) => Err(ApiError::BadRequest(err.body_text())),
        }
    }
}

/// The path's ids, with errors like [`Body`]'s.
pub struct Path<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned + Send> FromRequestParts<S> for Path<T> {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, ApiError> {
        match axum::extract::Path::from_request_parts(parts, state).await {
            Ok(axum::extract::Path(path)) => Ok(Self(path)),
            Err(err) if err.status().is_server_error() => Err(ApiError::internal(err.body_text())),
            Err(err) => Err(ApiError::BadRequest(err.body_text())),
        }
    }
}

/// The query's parameters, with errors like [`Body`]'s.
pub struct Query<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned> FromRequestParts<S> for Query<T> {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, ApiError> {
        match axum::extract::Query::from_request_parts(parts, state).await {
            Ok(axum::extract::Query(query)) => Ok(Self(query)),
            Err(err) => Err(ApiError::BadRequest(err.body_text())),
        }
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
