//! Errors in GitLab's forms: `message` for what its code refuses, `error` for what its parameter
//! checks do, and OAuth's `error` with `error_description` for tokens.

use axum::{
    Json,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};

#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    body: Value,
    /// For the `WWW-Authenticate` header.
    challenge: Option<String>,
}

pub type ApiResult<T> = Result<T, ApiError>;

impl ApiError {
    pub fn new(status: StatusCode, body: Value) -> Self {
        Self {
            status,
            body,
            challenge: None,
        }
    }

    fn oauth(status: StatusCode, error: &str, description: &str, scope: Option<&str>) -> Self {
        let mut body = json!({ "error": error, "error_description": description });
        let mut challenge = format!(
            "Bearer realm=\"Protected by OAuth 2.0\", error=\"{error}\", error_description=\"{description}\""
        );
        if let Some(scope) = scope {
            body["scope"] = scope.into();
            challenge += &format!(", scope=\"{scope}\"");
        }
        Self {
            status,
            body,
            challenge: Some(challenge),
        }
    }

    /// What isn't there, or what the caller may not know about, e.g. `Project`.
    pub fn not_found(what: &str) -> Self {
        Self::new(
            StatusCode::NOT_FOUND,
            json!({ "message": format!("404 {what} Not Found") }),
        )
    }

    /// A record that isn't there, where GitLab doesn't say which.
    pub fn no_record() -> Self {
        Self::new(StatusCode::NOT_FOUND, json!({ "message": "404 Not found" }))
    }

    /// A parameter of a wrong form, e.g. `page is invalid`.
    pub fn invalid(error: &str) -> Self {
        Self::new(StatusCode::BAD_REQUEST, json!({ "error": error }))
    }

    pub fn bad_request(message: &str) -> Self {
        let message = format!("400 Bad request - {message}");
        Self::new(StatusCode::BAD_REQUEST, json!({ "message": message }))
    }

    /// A note GitLab doesn't save. It shows the errors as Ruby writes them.
    pub fn note(field: &str, errors: &[&str]) -> Self {
        Self::bad_request(&format!("Note {{:{field}=>{errors:?}}}"))
    }

    pub fn forbidden() -> Self {
        Self::new(StatusCode::FORBIDDEN, json!({ "message": "403 Forbidden" }))
    }

    pub fn forbidden_as(reason: &str) -> Self {
        let message = format!("403 Forbidden - {reason}");
        Self::new(StatusCode::FORBIDDEN, json!({ "message": message }))
    }

    pub fn not_mergeable() -> Self {
        let message = json!({ "message": "405 Method Not Allowed" });
        Self::new(StatusCode::METHOD_NOT_ALLOWED, message)
    }

    pub fn conflict(message: &str) -> Self {
        Self::new(StatusCode::CONFLICT, json!({ "message": message }))
    }

    pub fn cannot_be_merged() -> Self {
        let message = json!({ "message": "Branch cannot be merged" });
        Self::new(StatusCode::UNPROCESSABLE_ENTITY, message)
    }

    /// No token, or one GitLab doesn't know.
    pub fn unauthorized() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            json!({ "message": "401 Unauthorized" }),
        )
    }

    pub fn expired() -> Self {
        Self::oauth(
            StatusCode::UNAUTHORIZED,
            "invalid_token",
            "Token is expired. You can either do re-authorization or token refresh.",
            None,
        )
    }

    pub fn revoked() -> Self {
        Self::oauth(
            StatusCode::UNAUTHORIZED,
            "invalid_token",
            "Token was revoked. You have to re-authorize from the user.",
            None,
        )
    }

    /// `scopes` are the ones that would do.
    pub fn insufficient_scope(scopes: &[&str]) -> Self {
        Self::oauth(
            StatusCode::FORBIDDEN,
            "insufficient_scope",
            "The request requires higher privileges than provided by the access token.",
            Some(&scopes.join(" ")),
        )
    }

    pub fn no_route() -> Self {
        Self::new(StatusCode::NOT_FOUND, json!({ "error": "404 Not Found" }))
    }

    pub fn method_not_allowed() -> Self {
        Self::new(
            StatusCode::METHOD_NOT_ALLOWED,
            json!({ "error": "405 Not Allowed" }),
        )
    }
}

/// Over the rate limit: the one answer of GitLab's API that isn't JSON.
pub fn too_many_requests() -> Response {
    (StatusCode::TOO_MANY_REQUESTS, "Retry later\n").into_response()
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut response = (self.status, Json(self.body)).into_response();
        if let Some(value) = self
            .challenge
            .and_then(|value| HeaderValue::from_str(&value).ok())
        {
            response
                .headers_mut()
                .insert(header::WWW_AUTHENTICATE, value);
        }
        response
    }
}
