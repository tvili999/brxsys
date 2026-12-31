use axum::{
    Json,
    extract::rejection::{BytesRejection, JsonRejection, QueryRejection},
    extract::{FromRequest, Request},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::{Serialize, de::DeserializeOwned};

/// Error type for API handlers, rendered as `{ "error": "..." }`.
/// Internal errors are logged and hidden from the client.
#[derive(Debug)]
pub enum ApiError {
    /// The call carries no user: the page was opened outside the system, or by a package's backend.
    Unauthorized,
    /// A package made the call for a user (the system marks it with `X-Brxsys-For-User`): it
    /// doesn't count as the user in person.
    MadeForUser,
    /// The call carries neither a user nor a package: it has no key, or one the system doesn't know.
    NoCaller,
    OnlyOnOwnPage,
    NotFound,
    /// Not found, saying what.
    Missing(String),
    BadRequest(String),
    Conflict(String),
    Unsupported(String),
    /// axum couldn't read the request's body or query.
    Rejected(StatusCode, String),
    /// The store couldn't be opened, e.g. its key is missing.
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

/// For handlers that take an extractor as a `Result`, so what it refuses is an error like the
/// others rather than axum's plain text.
macro_rules! from_rejection {
    ($($rejection:ty),*) => {
        $(impl From<$rejection> for ApiError {
            fn from(rejection: $rejection) -> Self {
                Self::Rejected(rejection.status(), rejection.body_text())
            }
        })*
    };
}

from_rejection!(BytesRejection, JsonRejection, QueryRejection);

/// JSON with values to keep secret in it. When it isn't as expected, serde's message can quote one,
/// so this one doesn't repeat it.
pub struct SecretJson<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned> FromRequest<S> for SecretJson<T> {
    type Rejection = ApiError;

    async fn from_request(request: Request, state: &S) -> Result<Self, ApiError> {
        match Json::from_request(request, state).await {
            Ok(Json(body)) => Ok(Self(body)),
            Err(JsonRejection::JsonDataError(err)) => Err(ApiError::Rejected(
                err.status(),
                "the body isn't as expected: something in it is missing, unknown or of the wrong \
                 type"
                    .into(),
            )),
            Err(other) => Err(other.into()),
        }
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
            Self::NoCaller => (
                StatusCode::UNAUTHORIZED,
                "call with a key: Authorization: Bearer <key>".into(),
            ),
            Self::OnlyOnOwnPage => (
                StatusCode::FORBIDDEN,
                "only the vault's own page can do this, for its user".into(),
            ),
            Self::NotFound => (StatusCode::NOT_FOUND, "not found".into()),
            Self::Missing(message) => (StatusCode::NOT_FOUND, message),
            Self::BadRequest(message) => (StatusCode::BAD_REQUEST, message),
            Self::Conflict(message) | Self::Unsupported(message) => (StatusCode::CONFLICT, message),
            Self::Rejected(status, message) => (status, message),
            Self::Unavailable(message) => (StatusCode::SERVICE_UNAVAILABLE, message),
            Self::Internal(err) => {
                tracing::error!(%err, "internal error");
                (StatusCode::INTERNAL_SERVER_ERROR, "internal error".into())
            }
        };
        (status, Json(ErrorBody { error })).into_response()
    }
}
