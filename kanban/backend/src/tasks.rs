//! Tasks on boards: their type, subtasks (a task's parent, on any board), dependencies (what a
//! task waits on, never in a cycle), and moves between columns and boards.

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{delete, get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{FromRow, SqliteConnection};

use crate::{
    AppState,
    attachments::{self, Attachment},
    automations, boards,
    comments::{self, Comment},
    error::{ApiError, line, text},
    events::{Change, NewEvent},
    metadata::{self, Metadata},
    patch::Patch,
    types::{self, TaskType},
    user::User,
};

const MAX_TITLE: usize = 200;
pub const MAX_TEXT: usize = 50_000;

/// A task as a board shows it: no description, but counts of what hangs off it.
#[derive(Serialize, FromRow, Debug)]
pub struct TaskCard {
    pub id: i64,
    pub board_id: i64,
    pub column_id: i64,
    pub parent_id: Option<i64>,
    pub parent_title: Option<String>,
    /// The colour of the parent's type, which may be another board's.
    pub parent_type_color: Option<String>,
    pub type_id: i64,
    pub type_name: String,
    pub type_color: String,
    pub type_icon: String,
    pub position: i64,
    pub title: String,
    pub created_by: String,
    pub created_at: String,
    pub updated_at: String,
    pub subtasks: i64,
    pub subtasks_done: i64,
    pub comments: i64,
    pub attachments: i64,
    /// Tasks it depends on that aren't done yet.
    pub waiting_on: i64,
    /// Why it's flagged, if it is.
    pub flag: Option<String>,
    /// Whether an automation runs for it.
    pub automated: bool,
}

#[derive(Serialize, FromRow, Debug, Clone)]
pub struct Task {
    pub id: i64,
    pub board_id: i64,
    pub column_id: i64,
    pub parent_id: Option<i64>,
    pub type_id: i64,
    pub position: i64,
    pub title: String,
    pub description: String,
    pub created_by: String,
    pub created_at: String,
    pub updated_at: String,
    /// Why it's flagged (a run of its pipeline failed); `None` when it isn't.
    pub flag: Option<String>,
}

/// Another task, as a task's page links to it.
#[derive(Serialize, FromRow, Debug, PartialEq)]
pub struct TaskRef {
    pub id: i64,
    pub title: String,
    pub type_id: i64,
    pub type_name: String,
    pub type_color: String,
    pub type_icon: String,
    pub board_id: i64,
    pub board_name: String,
    pub column_name: String,
    pub done: bool,
    /// Tasks it depends on that aren't done yet.
    pub waiting_on: i64,
}

/// A query for [`TaskRef`]s, ending in the given SQL (`t` is the task, `c` its column).
macro_rules! refs {
    ($tail:literal $(,)?) => {
        concat!(
            "SELECT t.id, t.title, t.type_id, ty.name AS type_name, ty.color AS type_color,
                 ty.icon AS type_icon, t.board_id, b.name AS board_name, c.name AS column_name,
                 c.done,
                 (SELECT COUNT(*) FROM task_dependencies d JOIN tasks o ON o.id = d.depends_on
                     JOIN columns oc ON oc.id = o.column_id
                     WHERE d.task_id = t.id AND NOT oc.done) AS waiting_on
             FROM tasks t JOIN boards b ON b.id = t.board_id JOIN columns c ON c.id = t.column_id
                 JOIN task_types ty ON ty.id = t.type_id ",
            $tail
        )
    };
}

/// A task with everything about it.
#[derive(Serialize)]
pub struct TaskDetail {
    #[serde(flatten)]
    task: Task,
    board_name: String,
    column_name: String,
    done: bool,
    type_name: String,
    type_color: String,
    type_icon: String,
    /// The kinds of task its board has.
    types: Vec<TaskType>,
    parent: Option<TaskRef>,
    subtasks: Vec<TaskRef>,
    /// What it waits on.
    depends_on: Vec<TaskRef>,
    /// What waits on it.
    blocks: Vec<TaskRef>,
    comments: Vec<Comment>,
    attachments: Vec<Attachment>,
    metadata: Metadata,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/tasks", get(search).post(create))
        .route("/tasks/{id}", get(detail).patch(update).delete(remove))
        .route("/tasks/{id}/move", post(move_task))
        .route("/tasks/{id}/dependencies", post(add_dependency))
        .route(
            "/tasks/{id}/dependencies/{depends_on}",
            delete(remove_dependency),
        )
}

pub async fn cards(conn: &mut SqliteConnection, board_id: i64) -> Result<Vec<TaskCard>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT t.id, t.board_id, t.column_id, t.parent_id, p.title AS parent_title,
             pty.color AS parent_type_color, t.type_id, ty.name AS type_name,
             ty.color AS type_color, ty.icon AS type_icon, t.position, t.title, t.created_by,
             t.created_at, t.updated_at,
             (SELECT COUNT(*) FROM tasks s WHERE s.parent_id = t.id) AS subtasks,
             (SELECT COUNT(*) FROM tasks s JOIN columns sc ON sc.id = s.column_id
                 WHERE s.parent_id = t.id AND sc.done) AS subtasks_done,
             (SELECT COUNT(*) FROM comments m WHERE m.task_id = t.id) AS comments,
             (SELECT COUNT(*) FROM attachments a WHERE a.task_id = t.id) AS attachments,
             (SELECT COUNT(*) FROM task_dependencies d JOIN tasks o ON o.id = d.depends_on
                 JOIN columns oc ON oc.id = o.column_id
                 WHERE d.task_id = t.id AND NOT oc.done) AS waiting_on,
             t.flag,
             EXISTS (SELECT 1 FROM runs r WHERE r.task_id = t.id AND r.status = 'running')
                 AS automated
         FROM tasks t JOIN columns c ON c.id = t.column_id
             JOIN task_types ty ON ty.id = t.type_id
             LEFT JOIN tasks p ON p.id = t.parent_id LEFT JOIN task_types pty ON pty.id = p.type_id
         WHERE t.board_id = ? ORDER BY c.position, t.position, t.id",
    )
    .bind(board_id)
    .fetch_all(conn)
    .await?)
}

#[derive(Deserialize)]
struct SearchQuery {
    #[serde(default)]
    q: String,
    limit: Option<i64>,
}

/// Tasks on any board whose title has the words, or whose number is the query (`12`, `#12`):
/// for picking a parent or a dependency.
async fn search(
    _: User,
    State(state): State<AppState>,
    Query(query): Query<SearchQuery>,
) -> Result<Json<Vec<TaskRef>>, ApiError> {
    let q = query.q.trim();
    let id: Option<i64> = q.trim_start_matches('#').parse().ok();
    let like = format!(
        "%{}%",
        q.replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_")
    );
    let found = sqlx::query_as(refs!(
        "WHERE t.id = ?1 OR t.title LIKE ?2 ESCAPE '\\'
         ORDER BY t.id = ?1 DESC, c.done, t.id DESC LIMIT ?3"
    ))
    .bind(id)
    .bind(like)
    .bind(query.limit.unwrap_or(20).clamp(1, 100))
    .fetch_all(&state.db)
    .await?;
    Ok(Json(found))
}

async fn detail(
    _: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<TaskDetail>, ApiError> {
    let mut conn = state.db.acquire().await?;
    let task = find(&mut conn, id).await?;
    let this = reference(&mut conn, id).await?;
    let parent = match task.parent_id {
        Some(parent) => Some(reference(&mut conn, parent).await?),
        None => None,
    };
    let subtasks = sqlx::query_as(refs!("WHERE t.parent_id = ? ORDER BY c.done, t.id",))
        .bind(id)
        .fetch_all(&mut *conn)
        .await?;
    let depends_on = sqlx::query_as(refs!(
        "JOIN task_dependencies d ON d.depends_on = t.id WHERE d.task_id = ? ORDER BY c.done, t.id",
    ))
    .bind(id)
    .fetch_all(&mut *conn)
    .await?;
    let blocks = sqlx::query_as(refs!(
        "JOIN task_dependencies d ON d.task_id = t.id WHERE d.depends_on = ? ORDER BY c.done, t.id",
    ))
    .bind(id)
    .fetch_all(&mut *conn)
    .await?;
    let comments = comments::of_task(&mut conn, id).await?;
    let attachments = attachments::of_task(&mut conn, id).await?;
    let metadata = metadata::of_task(&mut conn, id).await?;
    let types = types::of_board(&mut conn, task.board_id).await?;
    Ok(Json(TaskDetail {
        task,
        board_name: this.board_name,
        column_name: this.column_name,
        done: this.done,
        type_name: this.type_name,
        type_color: this.type_color,
        type_icon: this.type_icon,
        types,
        parent,
        subtasks,
        depends_on,
        blocks,
        comments,
        attachments,
        metadata,
    }))
}

#[derive(Deserialize)]
struct NewTask {
    board_id: i64,
    /// The board's first column when left out.
    #[serde(default)]
    column_id: Option<i64>,
    title: String,
    #[serde(default)]
    description: String,
    /// One of the board's types; the one called Task, else the first, when left out.
    #[serde(default)]
    type_id: Option<i64>,
    /// Makes it a subtask of this task.
    #[serde(default)]
    parent_id: Option<i64>,
    #[serde(default)]
    metadata: Metadata,
}

/// Adds a task at the bottom of a column.
async fn create(
    user: User,
    State(state): State<AppState>,
    Json(body): Json<NewTask>,
) -> Result<(StatusCode, Json<Task>), ApiError> {
    let title = line("title", &body.title, MAX_TITLE)?;
    text("description", &body.description, MAX_TEXT)?;
    metadata::check_all(&body.metadata)?;
    let mut change = Change::begin(&state, &user).await?;
    let board = boards::find(change.conn(), body.board_id)
        .await
        .map_err(|_| ApiError::BadRequest(format!("there's no board {}", body.board_id)))?;
    let columns = boards::columns(change.conn(), board.id).await?;
    let column = match body.column_id {
        Some(id) => columns
            .iter()
            .find(|column| column.id == id)
            .ok_or_else(|| ApiError::BadRequest(format!("the board has no column {id}")))?,
        None => columns
            .first()
            .ok_or_else(|| ApiError::internal("a board without columns"))?,
    };
    let type_id = match body.type_id {
        Some(id) => types::ensure_on_board(change.conn(), id, board.id)
            .await
            .map(|()| id)?,
        None => types::default(change.conn(), board.id).await?,
    };
    let parent = match body.parent_id {
        Some(id) => Some(ensure_exists(change.conn(), id).await?),
        None => None,
    };
    let mut task: Task = sqlx::query_as(
        "INSERT INTO tasks (board_id, column_id, parent_id, type_id, position, title, description,
             created_by)
         VALUES (?1, ?2, ?3, ?4,
             (SELECT COALESCE(MAX(position) + 1, 0) FROM tasks WHERE column_id = ?2), ?5, ?6, ?7)
         RETURNING *",
    )
    .bind(board.id)
    .bind(column.id)
    .bind(body.parent_id)
    .bind(type_id)
    .bind(&title)
    .bind(&body.description)
    .bind(change.actor.clone())
    .fetch_one(change.conn())
    .await?;
    for (name, value) in &body.metadata {
        metadata::store(change.conn(), task.id, name, value).await?;
    }
    let mut summary = format!("added #{} “{title}” to {}", task.id, column.name);
    if let Some(parent) = &parent {
        summary += &format!(" as a subtask of #{}", parent.id);
    }
    let mut data = json!({
        "column_id": column.id, "column": column.name, "parent_id": body.parent_id,
    });
    if !body.metadata.is_empty() {
        data["metadata"] = json!(body.metadata);
    }
    change
        .record(NewEvent {
            board_id: Some(board.id),
            task_id: Some(task.id),
            kind: "task.created",
            summary,
            data,
        })
        .await?;
    automations::flag_userless(&mut change, &task, column.id).await?;
    task = find(change.conn(), task.id).await?;
    change.commit(&state).await?;
    Ok((StatusCode::CREATED, Json(task)))
}

#[derive(Deserialize)]
struct TaskChanges {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    type_id: Option<i64>,
    /// `null` makes it a task of its own again.
    #[serde(default)]
    parent_id: Patch<i64>,
}

async fn update(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<TaskChanges>,
) -> Result<Json<Task>, ApiError> {
    let title = body
        .title
        .as_deref()
        .map(|title| line("title", title, MAX_TITLE))
        .transpose()?;
    if let Some(description) = &body.description {
        text("description", description, MAX_TEXT)?;
    }
    let mut change = Change::begin(&state, &user).await?;
    let before = find(change.conn(), id).await?;
    if let Some(type_id) = body.type_id {
        types::ensure_on_board(change.conn(), type_id, before.board_id).await?;
    }
    let parent = match body.parent_id {
        Patch::Set(Some(parent)) => {
            ensure_exists(change.conn(), parent).await?;
            // The parent can't be the task or one of its subtasks, at any depth.
            let cycle: bool = sqlx::query_scalar(
                "WITH RECURSIVE above(id) AS (
                     SELECT ?1 UNION SELECT t.parent_id FROM tasks t JOIN above ON t.id = above.id
                         WHERE t.parent_id IS NOT NULL
                 )
                 SELECT EXISTS (SELECT 1 FROM above WHERE id = ?2)",
            )
            .bind(parent)
            .bind(id)
            .fetch_one(change.conn())
            .await?;
            if cycle {
                return Err(ApiError::BadRequest(
                    "a task can't be a subtask of itself or of its own subtasks".into(),
                ));
            }
            Some(Some(parent))
        }
        Patch::Set(None) => Some(None),
        Patch::Missing => None,
    };

    let task: Task = sqlx::query_as(
        "UPDATE tasks SET title = COALESCE(?2, title), description = COALESCE(?3, description),
             type_id = COALESCE(?4, type_id),
             parent_id = CASE WHEN ?5 THEN ?6 ELSE parent_id END,
             updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE id = ?1 RETURNING *",
    )
    .bind(id)
    .bind(&title)
    .bind(&body.description)
    .bind(body.type_id)
    .bind(parent.is_some())
    .bind(parent.flatten())
    .fetch_one(change.conn())
    .await?;

    let mut changed = Vec::new();
    if task.title != before.title {
        changed.push("title");
    }
    if task.description != before.description {
        changed.push("description");
    }
    if task.type_id != before.type_id {
        changed.push("type");
    }
    if task.parent_id != before.parent_id {
        changed.push("parent");
    }
    if changed.is_empty() {
        // Nothing to record; the transaction is dropped.
        return Ok(Json(before));
    }
    let mut data = json!({ "fields": changed });
    if changed.contains(&"parent") {
        data["parent_id"] = json!(task.parent_id);
    }
    if changed.contains(&"type") {
        let name: String = sqlx::query_scalar("SELECT name FROM task_types WHERE id = ?")
            .bind(task.type_id)
            .fetch_one(change.conn())
            .await?;
        data["type"] = json!(name);
    }
    let summary = match (changed.as_slice(), task.parent_id) {
        (["parent"], Some(parent)) => format!("made #{id} a subtask of #{parent}"),
        (["parent"], None) => format!("made #{id} a task of its own"),
        (["type"], _) => {
            let name = data["type"].as_str().unwrap_or_default();
            format!("made #{id} “{}” a {}", task.title, name.to_lowercase())
        }
        _ => format!(
            "edited the {} of #{id} “{}”",
            changed.join(" and "),
            task.title
        ),
    };
    change
        .record(NewEvent {
            board_id: Some(task.board_id),
            task_id: Some(id),
            kind: "task.updated",
            summary,
            data,
        })
        .await?;
    change.commit(&state).await?;
    Ok(Json(task))
}

#[derive(Deserialize)]
struct Move {
    /// A column of any board: moving to another board's column moves the task there.
    column_id: i64,
    /// Where in the column, 0 for the top; past the end is the bottom.
    index: usize,
}

async fn move_task(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<Move>,
) -> Result<Json<Task>, ApiError> {
    let mut change = Change::begin(&state, &user).await?;
    let task = relocate(&mut change, id, body.column_id, Some(body.index), "", None).await?;
    change.commit(&state).await?;
    Ok(Json(task))
}

/// Moves a task to a column of any board, at `index` (the bottom when `None`), and records it;
/// `by` is added to the event's summary, and `by_run` is the automation's run that moved it, if
/// one did. Leaving its column clears its flag; entering a pipeline's column without a user flags
/// it (see [`automations::flag_userless`]).
pub async fn relocate(
    change: &mut Change,
    id: i64,
    column_id: i64,
    index: Option<usize>,
    by: &str,
    by_run: Option<i64>,
) -> Result<Task, ApiError> {
    let before = find(change.conn(), id).await?;
    let column = boards::column(change.conn(), column_id)
        .await
        .map_err(|_| ApiError::BadRequest(format!("there's no column {column_id}")))?;
    let mut order = column_order(change.conn(), column.id, Some(id)).await?;
    let index = index.unwrap_or(usize::MAX).min(order.len());
    if column.id == before.column_id && before.position == index as i64 {
        return Ok(before);
    }
    order.insert(index, id);
    // On another board, it takes that board's type of the same name, else its default.
    let type_id = if column.board_id == before.board_id {
        before.type_id
    } else {
        types::counterpart(change.conn(), before.type_id, column.board_id).await?
    };
    sqlx::query(
        "UPDATE tasks SET column_id = ?2, board_id = ?3, type_id = ?4,
             flag = CASE WHEN column_id = ?2 THEN flag END,
             updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE id = ?1",
    )
    .bind(id)
    .bind(column.id)
    .bind(column.board_id)
    .bind(type_id)
    .execute(change.conn())
    .await?;
    renumber(change.conn(), &order).await?;
    if column.id != before.column_id {
        // Close the gap it left.
        let rest = column_order(change.conn(), before.column_id, None).await?;
        renumber(change.conn(), &rest).await?;
    }
    let mut summary = if column.id == before.column_id {
        format!("reordered #{id} “{}” in {}", before.title, column.name)
    } else {
        format!("moved #{id} “{}” to {}", before.title, column.name)
    };
    let mut board = None;
    if column.board_id != before.board_id {
        let name = boards::find(change.conn(), column.board_id).await?.name;
        summary += &format!(" on “{name}”");
        board = Some(name);
    }
    summary += by;
    let mut data = json!({
        "from_board": before.board_id, "to_board": column.board_id,
        "from_column": before.column_id, "to_column": column.id, "index": index,
        "column": column.name,
    });
    if let Some(board) = board {
        data["board"] = json!(board);
    }
    if let Some(run) = by_run {
        data["by_run"] = json!(run);
    }
    change
        .record(NewEvent {
            board_id: Some(column.board_id),
            task_id: Some(id),
            kind: "task.moved",
            summary: summary.clone(),
            data: data.clone(),
        })
        .await?;
    if column.board_id != before.board_id {
        // The board it left hears of it too.
        change
            .record(NewEvent {
                board_id: Some(before.board_id),
                task_id: Some(id),
                kind: "task.moved",
                summary,
                data,
            })
            .await?;
    }
    let task = find(change.conn(), id).await?;
    if column.id != before.column_id {
        automations::flag_userless(change, &task, column.id).await?;
        return find(change.conn(), id).await;
    }
    Ok(task)
}

/// Deletes a task with its comments, files and metadata. Its subtasks stay, as tasks of their own.
async fn remove(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let mut change = Change::begin(&state, &user).await?;
    let task = find(change.conn(), id).await?;
    let files: Vec<i64> = attachments::of_task(change.conn(), id)
        .await?
        .into_iter()
        .map(|attachment| attachment.id)
        .collect();
    sqlx::query("DELETE FROM tasks WHERE id = ?")
        .bind(id)
        .execute(change.conn())
        .await?;
    let rest = column_order(change.conn(), task.column_id, None).await?;
    renumber(change.conn(), &rest).await?;
    change
        .record(NewEvent {
            board_id: Some(task.board_id),
            task_id: Some(id),
            kind: "task.deleted",
            summary: format!("deleted #{id} “{}”", task.title),
            data: json!({ "column_id": task.column_id, "title": task.title }),
        })
        .await?;
    change.commit(&state).await?;
    attachments::remove_files(&state, &files).await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct NewDependency {
    depends_on: i64,
}

/// Makes the task wait on another, on any board.
async fn add_dependency(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<NewDependency>,
) -> Result<StatusCode, ApiError> {
    let other = body.depends_on;
    if other == id {
        return Err(ApiError::BadRequest("a task can't wait on itself".into()));
    }
    let mut change = Change::begin(&state, &user).await?;
    let task = find(change.conn(), id).await?;
    ensure_exists(change.conn(), other).await?;
    // Refused if the other task already waits on this one, however indirectly.
    let cycle: bool = sqlx::query_scalar(
        "WITH RECURSIVE waits(id) AS (
             SELECT ?1 UNION SELECT d.depends_on FROM task_dependencies d JOIN waits ON d.task_id = waits.id
         )
         SELECT EXISTS (SELECT 1 FROM waits WHERE id = ?2)",
    )
    .bind(other)
    .bind(id)
    .fetch_one(change.conn())
    .await?;
    if cycle {
        return Err(ApiError::BadRequest(format!(
            "#{other} already waits on #{id}, so #{id} can't wait on it"
        )));
    }
    let added = sqlx::query(
        "INSERT INTO task_dependencies (task_id, depends_on) VALUES (?, ?) ON CONFLICT DO NOTHING",
    )
    .bind(id)
    .bind(other)
    .execute(change.conn())
    .await?
    .rows_affected();
    if added == 0 {
        return Ok(StatusCode::NO_CONTENT);
    }
    change
        .record(NewEvent {
            board_id: Some(task.board_id),
            task_id: Some(id),
            kind: "task.dependency_added",
            summary: format!("made #{id} wait on #{other}"),
            data: json!({ "depends_on": other }),
        })
        .await?;
    change.commit(&state).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_dependency(
    user: User,
    State(state): State<AppState>,
    Path((id, other)): Path<(i64, i64)>,
) -> Result<StatusCode, ApiError> {
    let mut change = Change::begin(&state, &user).await?;
    let task = find(change.conn(), id).await?;
    let removed = sqlx::query("DELETE FROM task_dependencies WHERE task_id = ? AND depends_on = ?")
        .bind(id)
        .bind(other)
        .execute(change.conn())
        .await?
        .rows_affected();
    if removed == 0 {
        return Err(ApiError::NotFound);
    }
    change
        .record(NewEvent {
            board_id: Some(task.board_id),
            task_id: Some(id),
            kind: "task.dependency_removed",
            summary: format!("#{id} no longer waits on #{other}"),
            data: json!({ "depends_on": other }),
        })
        .await?;
    change.commit(&state).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn find(conn: &mut SqliteConnection, id: i64) -> Result<Task, ApiError> {
    sqlx::query_as("SELECT * FROM tasks WHERE id = ?")
        .bind(id)
        .fetch_optional(conn)
        .await?
        .ok_or(ApiError::NotFound)
}

/// For a task given in a body: a missing one is a bad request, not a missing page.
async fn ensure_exists(conn: &mut SqliteConnection, id: i64) -> Result<Task, ApiError> {
    match find(conn, id).await {
        Err(ApiError::NotFound) => Err(ApiError::BadRequest(format!("there's no task #{id}"))),
        other => other,
    }
}

async fn reference(conn: &mut SqliteConnection, id: i64) -> Result<TaskRef, ApiError> {
    sqlx::query_as(refs!("WHERE t.id = ?"))
        .bind(id)
        .fetch_optional(conn)
        .await?
        .ok_or(ApiError::NotFound)
}

/// A column's tasks in order, without `except`.
async fn column_order(
    conn: &mut SqliteConnection,
    column_id: i64,
    except: Option<i64>,
) -> Result<Vec<i64>, ApiError> {
    Ok(sqlx::query_scalar(
        "SELECT id FROM tasks WHERE column_id = ? AND id IS NOT ? ORDER BY position, id",
    )
    .bind(column_id)
    .bind(except)
    .fetch_all(conn)
    .await?)
}

/// Gives the tasks positions 0, 1, … in the given order.
async fn renumber(conn: &mut SqliteConnection, order: &[i64]) -> Result<(), ApiError> {
    for (position, id) in order.iter().enumerate() {
        sqlx::query("UPDATE tasks SET position = ? WHERE id = ?")
            .bind(position as i64)
            .bind(id)
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}
