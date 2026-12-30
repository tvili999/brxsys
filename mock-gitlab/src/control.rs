//! The mock's own API, under `/mock`: what a developer or a test does to it. It asks for no token.

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    routing::{delete, get, post, put},
};
use serde_json::{Value, json};

use crate::{
    Shared, changing_projects,
    error::{ApiError, ApiResult},
    failures::{Active, Failure},
    merge_requests::{self, PATH},
    model::Gitlab,
    page,
    push::{self, Push},
    sample,
    situations::Situation,
};

pub fn router() -> Router<Shared> {
    Router::new()
        .route("/reset", post(reset))
        .route("/requests", get(requests).delete(clear))
        .route(&format!("{PATH}/push"), post(push))
        .route(PATH, put(situation))
        .route("/failures", get(failures).post(fail).delete(work))
        .route("/failures/{id}", delete(work_again))
        .merge(changing_projects::router())
        .merge(page::api())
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
    let mut traffic = mock.traffic();
    traffic.requests.clear();
    traffic.changes += 1;
    StatusCode::NO_CONTENT
}

/// Everything is as it was at the start.
async fn reset(State(mock): State<Shared>) -> StatusCode {
    let mut gitlab = mock.gitlab();
    let revision = gitlab.revision + 1;
    *gitlab = Gitlab {
        revision,
        ..sample::gitlab()
    };
    drop(gitlab);
    mock.traffic().reset();
    StatusCode::NO_CONTENT
}

async fn failures(State(mock): State<Shared>) -> Json<Value> {
    let traffic = mock.traffic();
    let failures: Vec<Value> = traffic.failures.iter().map(failure_json).collect();
    Json(json!({ "failures": failures }))
}

fn failure_json(active: &Active) -> Value {
    let mut body = json!(active.failure);
    body["id"] = active.id.into();
    body
}

/// Switches a failure on.
async fn fail(
    State(mock): State<Shared>,
    failure: Result<Json<Failure>, JsonRejection>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let Json(failure) = failure.map_err(|error| ApiError::invalid(&error.body_text()))?;
    failure.check()?;
    let mut traffic = mock.traffic();
    traffic.last_id += 1;
    let active = Active::new(traffic.last_id, failure);
    let answer = failure_json(&active);
    traffic.failures.push(active);
    traffic.changes += 1;
    Ok((StatusCode::CREATED, Json(answer)))
}

/// Switches all of them off.
async fn work(State(mock): State<Shared>) -> StatusCode {
    mock.traffic().failures.clear();
    StatusCode::NO_CONTENT
}

async fn work_again(State(mock): State<Shared>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    let mut traffic = mock.traffic();
    let mut failures = traffic.failures.iter();
    let at = failures
        .position(|active| active.id.to_string() == id)
        .ok_or_else(|| ApiError::not_found("Failure"))?;
    traffic.failures.remove(at);
    Ok(StatusCode::NO_CONTENT)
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
    gitlab.revision += 1;
    Ok((StatusCode::CREATED, Json(json!({ "version_id": version }))))
}

async fn situation(
    State(mock): State<Shared>,
    Path((project, iid)): Path<(String, String)>,
    situation: Result<Json<Situation>, JsonRejection>,
) -> ApiResult<StatusCode> {
    let Json(situation) = situation.map_err(|error| ApiError::invalid(&error.body_text()))?;
    situation.check()?;
    let mut gitlab = mock.gitlab();
    let at = merge_requests::locate(&gitlab, &project, &iid, |_| true)?;
    situation.put(&mut gitlab.merge_requests[at]);
    gitlab.revision += 1;
    Ok(StatusCode::NO_CONTENT)
}
