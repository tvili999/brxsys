//! The mock's own API, under `/mock`: what a developer or a test does to it. It asks for no token.

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    routing::{get, post},
};
use serde_json::{Value, json};

use crate::{
    Shared,
    error::{ApiError, ApiResult},
    merge_requests::{self, PATH},
    push::{self, Push},
    sample,
};

pub fn router() -> Router<Shared> {
    Router::new()
        .route("/reset", post(reset))
        .route("/requests", get(requests).delete(clear))
        .route(&format!("{PATH}/push"), post(push))
        .fallback(async || ApiError::no_route())
        .method_not_allowed_fallback(async || ApiError::method_not_allowed())
}

/// The newest first.
async fn requests(State(mock): State<Shared>) -> Json<Value> {
    let traffic = mock.traffic();
    let requests: Vec<_> = traffic.requests.iter().rev().collect();
    Json(json!({ "requests": requests }))
}

async fn clear(State(mock): State<Shared>) -> StatusCode {
    mock.traffic().requests.clear();
    StatusCode::NO_CONTENT
}

/// Everything is as it was at the start.
async fn reset(State(mock): State<Shared>) -> StatusCode {
    *mock.gitlab() = sample::gitlab();
    mock.traffic().reset();
    StatusCode::NO_CONTENT
}

async fn push(
    State(mock): State<Shared>,
    Path((project, iid)): Path<(String, String)>,
    push: Result<Json<Push>, JsonRejection>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let Json(push) = push.map_err(|error| ApiError::invalid(&error.body_text()))?;
    let mut gitlab = mock.gitlab();
    let at = merge_requests::locate(&gitlab, &project, &iid, |_| true)?;
    let version = push::push(&mut gitlab, at, &push)?;
    Ok((StatusCode::CREATED, Json(json!({ "version_id": version }))))
}
