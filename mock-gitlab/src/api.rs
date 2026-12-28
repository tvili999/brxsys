//! GitLab's REST API v4, the part a merge request's viewer needs.

use axum::{Json, Router, routing::get};
use serde_json::{Value, json};

use crate::{Shared, error::ApiError};

pub fn router(mock: Shared) -> Router<Shared> {
    Router::new()
        .route("/version", get(version))
        .fallback(async || ApiError::no_route())
        .method_not_allowed_fallback(async || ApiError::method_not_allowed())
        .with_state(mock)
}

async fn version() -> Json<Value> {
    Json(json!({ "version": "19.7.0-ee", "revision": "0123456789a" }))
}
