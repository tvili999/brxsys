//! Metadata of tasks: text values under names, for people, sessions and other packages to attach
//! things the kanban knows nothing about, e.g. the address of a merge request. It gives no name a
//! meaning, and checks only the limits here.

use std::collections::BTreeMap;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::put,
};
use serde::Deserialize;
use serde_json::json;
use sqlx::SqliteConnection;

use crate::{
    AppState,
    error::{ApiError, text},
    events::{Change, NewEvent},
    tasks,
    user::User,
};

const MAX_NAME: usize = 64;
const MAX_VALUE: usize = 2_000;
const MAX_PER_TASK: usize = 50;

/// A task's values by name.
pub type Metadata = BTreeMap<String, String>;

pub fn router() -> Router<AppState> {
    Router::new().route("/tasks/{id}/metadata/{name}", put(set).delete(remove))
}

pub async fn of_task(conn: &mut SqliteConnection, task_id: i64) -> Result<Metadata, ApiError> {
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT name, value FROM task_metadata WHERE task_id = ?")
            .bind(task_id)
            .fetch_all(conn)
            .await?;
    Ok(rows.into_iter().collect())
}

/// Checks that metadata can have the name.
pub fn check_name(name: &str) -> Result<(), ApiError> {
    let allowed = |c: char| matches!(c, 'a'..='z' | '0'..='9' | '_' | '-' | '.');
    if name.is_empty() || name.len() > MAX_NAME || !name.chars().all(allowed) {
        return Err(ApiError::BadRequest(format!(
            "a metadata name must be 1 to {MAX_NAME} characters of a-z, 0-9, “_”, “-” and “.”"
        )));
    }
    // Clients resolve these in a path, so the value couldn't be changed or removed.
    if name == "." || name == ".." {
        return Err(ApiError::BadRequest(
            "a metadata name can't be “.” or “..”".into(),
        ));
    }
    Ok(())
}

fn check(name: &str, value: &str) -> Result<(), ApiError> {
    check_name(name)?;
    if value.trim().is_empty() {
        return Err(ApiError::BadRequest(format!(
            "the value of “{name}” can't be empty"
        )));
    }
    text(&format!("value of “{name}”"), value, MAX_VALUE)
}

/// Checks the metadata a new task comes with.
pub fn check_all(metadata: &Metadata) -> Result<(), ApiError> {
    if metadata.len() > MAX_PER_TASK {
        return Err(ApiError::BadRequest(format!(
            "a task can have at most {MAX_PER_TASK} metadata values"
        )));
    }
    metadata
        .iter()
        .try_for_each(|(name, value)| check(name, value))
}

pub async fn store(
    conn: &mut SqliteConnection,
    task_id: i64,
    name: &str,
    value: &str,
) -> Result<(), ApiError> {
    sqlx::query(
        "INSERT INTO task_metadata (task_id, name, value) VALUES (?, ?, ?)
         ON CONFLICT DO UPDATE SET value = excluded.value",
    )
    .bind(task_id)
    .bind(name)
    .bind(value)
    .execute(conn)
    .await?;
    Ok(())
}

#[derive(Deserialize)]
struct NewValue {
    value: String,
}

/// Adds a value or replaces the one of that name.
async fn set(
    user: User,
    State(state): State<AppState>,
    Path((id, name)): Path<(i64, String)>,
    Json(NewValue { value }): Json<NewValue>,
) -> Result<StatusCode, ApiError> {
    check(&name, &value)?;
    let mut change = Change::begin(&state, &user).await?;
    let task = tasks::find(change.conn(), id).await?;
    let metadata = of_task(change.conn(), id).await?;
    let before = metadata.get(&name);
    if before == Some(&value) {
        return Ok(StatusCode::NO_CONTENT);
    }
    if before.is_none() && metadata.len() >= MAX_PER_TASK {
        return Err(ApiError::Conflict(format!(
            "the task has {MAX_PER_TASK} metadata values already, which is the most it can have"
        )));
    }
    store(change.conn(), id, &name, &value).await?;
    change
        .record(NewEvent {
            board_id: Some(task.board_id),
            task_id: Some(id),
            kind: "task.metadata_set",
            summary: format!("set the metadata “{name}” of #{id} “{}”", task.title),
            data: json!({ "name": name, "before": before, "after": value }),
        })
        .await?;
    change.commit(&state).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove(
    user: User,
    State(state): State<AppState>,
    Path((id, name)): Path<(i64, String)>,
) -> Result<StatusCode, ApiError> {
    let mut change = Change::begin(&state, &user).await?;
    let task = tasks::find(change.conn(), id).await?;
    let before: String = sqlx::query_scalar(
        "DELETE FROM task_metadata WHERE task_id = ? AND name = ? RETURNING value",
    )
    .bind(id)
    .bind(&name)
    .fetch_optional(change.conn())
    .await?
    .ok_or(ApiError::NotFound)?;
    change
        .record(NewEvent {
            board_id: Some(task.board_id),
            task_id: Some(id),
            kind: "task.metadata_removed",
            summary: format!("removed the metadata “{name}” of #{id} “{}”", task.title),
            data: json!({ "name": name, "before": before, "after": null }),
        })
        .await?;
    change.commit(&state).await?;
    Ok(StatusCode::NO_CONTENT)
}
