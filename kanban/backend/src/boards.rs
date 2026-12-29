//! Boards, in folders, and their columns: the stages their tasks go through, in order.

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, patch, post},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{FromRow, SqliteConnection};

use crate::{
    AppState, attachments,
    error::{ApiError, line, text, tone},
    events::{Change, NewEvent},
    folders,
    patch::Patch,
    tasks::{self, TaskCard},
    types::{self, TaskType},
    user::User,
};

const MAX_NAME: usize = 100;
const MAX_DESCRIPTION: usize = 5_000;
const MAX_COLUMNS: usize = 20;

#[derive(Serialize, FromRow, Debug, Clone)]
pub struct Board {
    pub id: i64,
    pub folder_id: Option<i64>,
    pub name: String,
    pub description: String,
    pub color: String,
    pub created_at: String,
}

#[derive(Serialize, FromRow, Debug, Clone)]
pub struct Column {
    pub id: i64,
    pub board_id: i64,
    pub name: String,
    pub position: i64,
    /// Tasks here are finished: what waits on them can go on.
    pub done: bool,
}

/// A board with everything on it.
#[derive(Serialize)]
struct BoardView {
    board: Board,
    columns: Vec<Column>,
    /// The kinds of task the board has.
    types: Vec<TaskType>,
    /// Every task, by column and position.
    tasks: Vec<TaskCard>,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/boards", post(create))
        .route("/boards/{id}", get(view).patch(update).delete(delete))
        .route("/boards/{id}/columns", post(add_column))
        .route("/columns/{id}", patch(update_column).delete(delete_column))
        .route("/columns/{id}/move", post(move_column))
}

#[derive(Deserialize)]
struct NewColumn {
    name: String,
    #[serde(default)]
    done: bool,
}

#[derive(Deserialize)]
struct NewBoard {
    name: String,
    #[serde(default)]
    folder_id: Option<i64>,
    #[serde(default)]
    description: String,
    #[serde(default)]
    color: Option<String>,
    /// The columns to start with; To do, In progress and Done when left out.
    #[serde(default)]
    columns: Option<Vec<NewColumn>>,
}

async fn create(
    user: User,
    State(state): State<AppState>,
    Json(body): Json<NewBoard>,
) -> Result<(StatusCode, Json<Board>), ApiError> {
    let name = line("name", &body.name, MAX_NAME)?;
    text("description", &body.description, MAX_DESCRIPTION)?;
    let color = tone(body.color.as_deref().unwrap_or("accent"))?;
    let columns = body.columns.unwrap_or_else(|| {
        [("To do", false), ("In progress", false), ("Done", true)]
            .map(|(name, done)| NewColumn {
                name: name.into(),
                done,
            })
            .into()
    });
    if columns.is_empty() || columns.len() > MAX_COLUMNS {
        return Err(ApiError::BadRequest(format!(
            "a board needs 1 to {MAX_COLUMNS} columns"
        )));
    }
    let columns = columns
        .into_iter()
        .map(|column| Ok((line("column name", &column.name, MAX_NAME)?, column.done)))
        .collect::<Result<Vec<_>, ApiError>>()?;

    let mut change = Change::begin(&state, &user).await?;
    if let Some(folder) = body.folder_id {
        folders::ensure_exists(change.conn(), folder).await?;
    }
    let board: Board = sqlx::query_as(
        "INSERT INTO boards (folder_id, name, description, color) VALUES (?, ?, ?, ?) RETURNING *",
    )
    .bind(body.folder_id)
    .bind(&name)
    .bind(&body.description)
    .bind(&color)
    .fetch_one(change.conn())
    .await?;
    for (position, (name, done)) in columns.iter().enumerate() {
        sqlx::query("INSERT INTO columns (board_id, name, position, done) VALUES (?, ?, ?, ?)")
            .bind(board.id)
            .bind(name)
            .bind(position as i64)
            .bind(done)
            .execute(change.conn())
            .await?;
    }
    types::seed(change.conn(), board.id).await?;
    change
        .record(NewEvent {
            board_id: Some(board.id),
            task_id: None,
            kind: "board.created",
            summary: format!("created the board “{name}”"),
            data: json!({}),
        })
        .await?;
    change.commit(&state).await?;
    Ok((StatusCode::CREATED, Json(board)))
}

async fn view(
    _: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<BoardView>, ApiError> {
    let mut conn = state.db.acquire().await?;
    let board = find(&mut conn, id).await?;
    let columns = columns(&mut conn, id).await?;
    let types = types::of_board(&mut conn, id).await?;
    let tasks = tasks::cards(&mut conn, id).await?;
    Ok(Json(BoardView {
        board,
        columns,
        types,
        tasks,
    }))
}

#[derive(Deserialize)]
struct BoardChanges {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    color: Option<String>,
    /// `null` moves the board to the top of the tree.
    #[serde(default)]
    folder_id: Patch<i64>,
}

async fn update(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<BoardChanges>,
) -> Result<Json<Board>, ApiError> {
    let name = body
        .name
        .as_deref()
        .map(|name| line("name", name, MAX_NAME))
        .transpose()?;
    if let Some(description) = &body.description {
        text("description", description, MAX_DESCRIPTION)?;
    }
    let color = body.color.as_deref().map(tone).transpose()?;
    let mut change = Change::begin(&state, &user).await?;
    let before = find(change.conn(), id).await?;
    let folder_id = match body.folder_id {
        Patch::Set(Some(folder)) => {
            folders::ensure_exists(change.conn(), folder).await?;
            Some(Some(folder))
        }
        Patch::Set(None) => Some(None),
        Patch::Missing => None,
    };
    sqlx::query(
        "UPDATE boards SET name = COALESCE(?2, name), description = COALESCE(?3, description),
             color = COALESCE(?4, color), folder_id = CASE WHEN ?5 THEN ?6 ELSE folder_id END
         WHERE id = ?1",
    )
    .bind(id)
    .bind(&name)
    .bind(&body.description)
    .bind(&color)
    .bind(folder_id.is_some())
    .bind(folder_id.flatten())
    .execute(change.conn())
    .await?;
    let board = find(change.conn(), id).await?;
    let summary = if board.name != before.name {
        format!("renamed the board “{}” to “{}”", before.name, board.name)
    } else if board.folder_id != before.folder_id {
        format!("moved the board “{}”", board.name)
    } else {
        format!("changed the board “{}”", board.name)
    };
    change
        .record(NewEvent {
            board_id: Some(id),
            task_id: None,
            kind: "board.updated",
            summary,
            data: json!({}),
        })
        .await?;
    change.commit(&state).await?;
    Ok(Json(board))
}

/// Deletes the board with its columns, tasks, comments and files.
async fn delete(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let mut change = Change::begin(&state, &user).await?;
    let board = find(change.conn(), id).await?;
    let files = attachments::of_board(change.conn(), id).await?;
    // Subtasks on other boards keep going without their parent; dependencies go with the tasks.
    sqlx::query(
        "UPDATE tasks SET parent_id = NULL
         WHERE parent_id IN (SELECT id FROM tasks WHERE board_id = ?1) AND board_id != ?1",
    )
    .bind(id)
    .execute(change.conn())
    .await?;
    sqlx::query("DELETE FROM tasks WHERE board_id = ?")
        .bind(id)
        .execute(change.conn())
        .await?;
    sqlx::query("DELETE FROM boards WHERE id = ?")
        .bind(id)
        .execute(change.conn())
        .await?;
    change
        .record(NewEvent {
            board_id: Some(id),
            task_id: None,
            kind: "board.deleted",
            summary: format!("deleted the board “{}”", board.name),
            data: json!({}),
        })
        .await?;
    change.commit(&state).await?;
    attachments::remove_files(&state, &files).await;
    Ok(StatusCode::NO_CONTENT)
}

async fn add_column(
    user: User,
    State(state): State<AppState>,
    Path(board_id): Path<i64>,
    Json(body): Json<NewColumn>,
) -> Result<(StatusCode, Json<Column>), ApiError> {
    let name = line("column name", &body.name, MAX_NAME)?;
    let mut change = Change::begin(&state, &user).await?;
    let board = find(change.conn(), board_id).await?;
    if columns(change.conn(), board_id).await?.len() >= MAX_COLUMNS {
        return Err(ApiError::Conflict(format!(
            "a board can have at most {MAX_COLUMNS} columns"
        )));
    }
    let column: Column = sqlx::query_as(
        "INSERT INTO columns (board_id, name, position, done)
         VALUES (?1, ?2, (SELECT COALESCE(MAX(position) + 1, 0) FROM columns WHERE board_id = ?1), ?3)
         RETURNING *",
    )
    .bind(board_id)
    .bind(&name)
    .bind(body.done)
    .fetch_one(change.conn())
    .await?;
    change
        .record(NewEvent {
            board_id: Some(board_id),
            task_id: None,
            kind: "column.created",
            summary: format!("added the column “{name}” to “{}”", board.name),
            data: json!({ "column_id": column.id }),
        })
        .await?;
    change.commit(&state).await?;
    Ok((StatusCode::CREATED, Json(column)))
}

#[derive(Deserialize)]
struct ColumnChanges {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    done: Option<bool>,
}

async fn update_column(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<ColumnChanges>,
) -> Result<Json<Column>, ApiError> {
    let name = body
        .name
        .as_deref()
        .map(|name| line("column name", name, MAX_NAME))
        .transpose()?;
    let mut change = Change::begin(&state, &user).await?;
    let before = column(change.conn(), id).await?;
    let column: Column = sqlx::query_as(
        "UPDATE columns SET name = COALESCE(?2, name), done = COALESCE(?3, done) WHERE id = ?1
         RETURNING *",
    )
    .bind(id)
    .bind(&name)
    .bind(body.done)
    .fetch_one(change.conn())
    .await?;
    let summary = if column.name != before.name {
        format!("renamed the column “{}” to “{}”", before.name, column.name)
    } else if column.done {
        format!("made “{}” a done column", column.name)
    } else {
        format!("made “{}” a column for work in progress", column.name)
    };
    change
        .record(NewEvent {
            board_id: Some(column.board_id),
            task_id: None,
            kind: "column.updated",
            summary,
            data: json!({ "column_id": id }),
        })
        .await?;
    change.commit(&state).await?;
    Ok(Json(column))
}

#[derive(Deserialize)]
struct ColumnMove {
    /// Where among the board's columns, 0 for the first.
    index: usize,
}

async fn move_column(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<ColumnMove>,
) -> Result<Json<Vec<Column>>, ApiError> {
    let mut change = Change::begin(&state, &user).await?;
    let moved = column(change.conn(), id).await?;
    let mut order: Vec<i64> = columns(change.conn(), moved.board_id)
        .await?
        .into_iter()
        .map(|column| column.id)
        .filter(|&other| other != id)
        .collect();
    order.insert(body.index.min(order.len()), id);
    for (position, column) in order.iter().enumerate() {
        sqlx::query("UPDATE columns SET position = ? WHERE id = ?")
            .bind(position as i64)
            .bind(column)
            .execute(change.conn())
            .await?;
    }
    change
        .record(NewEvent {
            board_id: Some(moved.board_id),
            task_id: None,
            kind: "column.moved",
            summary: format!("moved the column “{}”", moved.name),
            data: json!({ "column_id": id, "index": body.index }),
        })
        .await?;
    let columns = columns(change.conn(), moved.board_id).await?;
    change.commit(&state).await?;
    Ok(Json(columns))
}

/// The column's name in the summary of its `column.deleted` event.
pub fn deleted_name(summary: &str) -> Option<String> {
    let name = summary.strip_prefix("deleted the column “")?;
    Some(name.strip_suffix('”')?.to_owned())
}

/// Deletes an empty column; a board keeps at least one.
async fn delete_column(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let mut change = Change::begin(&state, &user).await?;
    let column = column(change.conn(), id).await?;
    let tasks: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tasks WHERE column_id = ?")
        .bind(id)
        .fetch_one(change.conn())
        .await?;
    if tasks > 0 {
        return Err(ApiError::Conflict(format!(
            "“{}” still has {tasks} task(s); move them first",
            column.name
        )));
    }
    let rest: Vec<i64> = columns(change.conn(), column.board_id)
        .await?
        .into_iter()
        .map(|column| column.id)
        .filter(|&other| other != id)
        .collect();
    if rest.is_empty() {
        return Err(ApiError::Conflict(
            "a board needs at least one column".into(),
        ));
    }
    sqlx::query("DELETE FROM columns WHERE id = ?")
        .bind(id)
        .execute(change.conn())
        .await?;
    for (position, column) in rest.iter().enumerate() {
        sqlx::query("UPDATE columns SET position = ? WHERE id = ?")
            .bind(position as i64)
            .bind(column)
            .execute(change.conn())
            .await?;
    }
    change
        .record(NewEvent {
            board_id: Some(column.board_id),
            task_id: None,
            kind: "column.deleted",
            summary: format!("deleted the column “{}”", column.name),
            data: json!({ "column_id": id }),
        })
        .await?;
    change.commit(&state).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn find(conn: &mut SqliteConnection, id: i64) -> Result<Board, ApiError> {
    sqlx::query_as("SELECT * FROM boards WHERE id = ?")
        .bind(id)
        .fetch_optional(conn)
        .await?
        .ok_or(ApiError::NotFound)
}

pub async fn columns(conn: &mut SqliteConnection, board_id: i64) -> Result<Vec<Column>, ApiError> {
    Ok(
        sqlx::query_as("SELECT * FROM columns WHERE board_id = ? ORDER BY position, id")
            .bind(board_id)
            .fetch_all(conn)
            .await?,
    )
}

pub async fn column(conn: &mut SqliteConnection, id: i64) -> Result<Column, ApiError> {
    sqlx::query_as("SELECT * FROM columns WHERE id = ?")
        .bind(id)
        .fetch_optional(conn)
        .await?
        .ok_or(ApiError::NotFound)
}
