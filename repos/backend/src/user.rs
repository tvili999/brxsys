use axum::{
    Json,
    extract::FromRequestParts,
    http::{StatusCode, request::Parts},
    response::{IntoResponse, Response},
};
use serde_json::json;

pub struct User(pub i64);

impl<S: Send + Sync> FromRequestParts<S> for User {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Response> {
        let id = parts.headers.get("x-brxsys-user");
        let id = id.and_then(|id| id.to_str().ok()?.parse().ok());
        id.map(Self).ok_or_else(|| {
            let error = json!({ "error": "Nobody is signed in." });
            (StatusCode::UNAUTHORIZED, Json(error)).into_response()
        })
    }
}
