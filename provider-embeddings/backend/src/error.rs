use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use brxsys_embedding_provider_api::ErrorBody;

/// A refused call, answered with `{ "error": "..." }`.
#[derive(Debug)]
pub struct Refused(pub StatusCode, pub String);

impl IntoResponse for Refused {
    fn into_response(self) -> Response {
        (self.0, Json(ErrorBody { error: self.1 })).into_response()
    }
}
