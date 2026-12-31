//! Chat sessions and their messages. Sending a message starts a run (see `runs.rs`), which the
//! session's provider answers.

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, patch, post},
};
use std::{collections::VecDeque, sync::Arc};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{FromRow, SqliteExecutor};

use brxsys_provider_api::{Effort, Usage};

use crate::{
    AppState, attachments,
    error::ApiError,
    folders, folds,
    patch::Patch,
    providers::ServedBy,
    runs::{self, RunEvent, SideJob, Who},
    uis,
    user::User,
};

const MAX_TITLE_LEN: usize = 200;
const MAX_ID_LEN: usize = 200;
pub const MAX_MESSAGE_LEN: usize = 100_000;
/// How many messages a page of them has when the call doesn't say, and at most.
const DEFAULT_PAGE_SIZE: i64 = 50;
const MAX_PAGE_SIZE: i64 = 500;
/// The field that marks a text block as the note of an approvals change (see `approvals_note`).
pub const APPROVALS_NOTE: &str = "approvals";
/// The field that marks a text block as a package's message rather than the user's (see
/// [`start_turn`]), with the package's name. The model sees it as the user's text.
const WATCHDOG: &str = "watchdog";
/// The field that marks a text block as a note a package added without asking for a reply (see
/// [`add_note`]), with the package's name. The model sees it, introduced as such, with the next
/// message (see `runs::provider_messages`).
pub const NOTE: &str = "note";
/// The field that marks a text block as the user's answer of a UI (see `uis.rs`), with which one: its
/// id and its name, as `{"id": 5, "ui": "<package>/<name>"}`. The model reads the answer in the text.
pub const UI_ANSWER: &str = "ui_answer";
/// What `last_end` holds while a run goes on.
const RUNNING: &str = "running";

/// A session's last activity: its last message, reply or compaction (`updated_at`), or the start
/// or end of its last run, or the last of its voice conversation, whichever came latest, its
/// subagents' included (they go with it, so a subagent at work keeps its parent). A temporary
/// session's clock runs from it.
macro_rules! last_active {
    () => {
        "max(sessions.updated_at, COALESCE(sessions.last_end_at, sessions.updated_at),
             COALESCE((SELECT max(max(sub.updated_at, COALESCE(sub.last_end_at, sub.updated_at)))
                       FROM sessions AS sub WHERE sub.parent_id = sessions.id),
                      sessions.updated_at),
             COALESCE((SELECT voice.created_at FROM voice_events AS voice
                       WHERE voice.session_id = sessions.id ORDER BY voice.id DESC LIMIT 1),
                      sessions.updated_at))"
    };
}

/// The session columns, as a macro so queries stay `&'static str` (sqlx only takes dynamic SQL
/// marked safe).
macro_rules! session_columns {
    () => {
        concat!(
            "id, folder_id, title, provider, model, effort, approvals, created_at, updated_at, \
             context_used, context_window, parent_id, parent_call, last_end, last_error, \
             last_end_at, saved_at, phase, next_phase, work_in_branches, branch_at, open_from, \
             EXISTS (SELECT 1 FROM folds WHERE folds.session_id = sessions.id \
             AND folds.unfolded_at IS NULL) AS has_folds, \
             EXISTS (SELECT 1 FROM uis WHERE uis.session_id = sessions.id AND uis.waiting) \
             AS ui_waiting, \
             CASE WHEN saved_at IS NULL AND parent_id IS NULL THEN strftime('%Y-%m-%dT%H:%M:%fZ', ",
            last_active!(),
            ", '+' || (SELECT temporary_session_days FROM settings WHERE id = 1) || ' days') \
             END AS expires_at"
        )
    };
}

#[derive(Serialize, FromRow)]
pub struct Session {
    pub id: i64,
    folder_id: Option<i64>,
    title: String,
    /// What the session talks to: a provider package, one of its models and an effort level.
    /// Unset until chosen.
    #[serde(flatten)]
    #[sqlx(flatten)]
    pub model: ModelChoice,
    /// How readily its agent asks for approval: `normal` or `relaxed`.
    pub approvals: String,
    created_at: String,
    updated_at: String,
    /// How full its context is, as its last measured reply left it.
    #[sqlx(flatten)]
    context: ContextSize,
    /// Whether a reply is on the way.
    #[sqlx(skip)]
    running: bool,
    /// Whether it waits for the user: its run for them to approve a call, or its last reply for
    /// them to answer a UI in it.
    #[sqlx(skip)]
    waiting: bool,
    /// Whether its last reply has a UI the user hasn't answered: part of `waiting`.
    #[serde(skip)]
    ui_waiting: bool,
    /// For a subagent: the session that started it, and the id of the `agents_start` call that
    /// did.
    pub parent_id: Option<i64>,
    /// Whether its model may give subagents the whole conversation (see `runs/side_job.rs`). Taken by the
    /// next message's run; always off for a subagent.
    pub work_in_branches: bool,
    /// For a subagent that knows its parent's conversation: the last message of it that it knows.
    pub branch_at: Option<i64>,
    /// Whether a part of it is folded (see `folds.rs`).
    #[serde(skip)]
    pub has_folds: bool,
    /// The first message of its open work, which is folded when it's done (see `runs/fold.rs`).
    #[serde(skip)]
    pub open_from: Option<i64>,
    parent_call: Option<String>,
    /// How its last run ended (`end_turn`, `stopped`, `error`, `round_limit`; `running` while one
    /// goes on), and with what error: how a subagent's card shows it once it's over.
    last_end: Option<String>,
    last_error: Option<String>,
    /// When that run started (while it goes on) or ended.
    last_end_at: Option<String>,
    /// When it was saved; null while it's temporary, and deleted once it's been inactive for the
    /// days the settings say (see [`remove_expired`]).
    saved_at: Option<String>,
    /// For an auto model (see `router.rs`): the tier its requests go to (null until the first),
    /// and the one the user chose for the next request, until it's made.
    pub phase: Option<String>,
    next_phase: Option<String>,
    /// When a temporary session will be deleted if nothing happens in it; null for a saved one and
    /// for a subagent, which goes with its parent.
    expires_at: Option<String>,
}

impl Session {
    /// With what only the runs know: whether it has one, and with that whether it waits.
    fn with_run(mut self, runs: &runs::Runs) -> Self {
        self.running = runs.is_running(self.id);
        self.waiting = is_waiting(runs, self.id, self.running, self.ui_waiting);
        self
    }
}

/// Whether a session waits for the user: for an approval while it runs, for the answer of a UI
/// (`ui_waiting`) while it doesn't.
fn is_waiting(runs: &runs::Runs, id: i64, running: bool, ui_waiting: bool) -> bool {
    if running { runs.is_waiting(id) } else { ui_waiting }
}

#[derive(Serialize, Deserialize, FromRow, Default, Clone, Debug, PartialEq)]
pub struct ModelChoice {
    pub provider: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// How full a session's context is, in tokens: the prompt of its last measured request (system
/// prompt and tools included) and that reply, and the window of the model that answered it. `used`
/// is null until a reply reports what it took, and again after a compaction; `window` is null also
/// when the provider doesn't say.
#[derive(Serialize, FromRow, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ContextSize {
    #[sqlx(rename = "context_used")]
    pub used: Option<i64>,
    #[sqlx(rename = "context_window")]
    pub window: Option<i64>,
}

/// What a stored message changes about its session's [`ContextSize`].
#[derive(Clone, Copy, Debug)]
pub enum ContextChange {
    /// Nothing, e.g. tool results, or a reply whose provider reported no usage: the last known
    /// size stays.
    Keep,
    /// A reply, with the tokens it took and the window of the model that wrote it.
    Measured { usage: Usage, window: Option<u64> },
    /// A compaction's summary: the model sees less now, and how much isn't known until it answers.
    Cleared,
}

impl ContextChange {
    /// The session's size after it; `None` when it stays as it was.
    pub fn size(self) -> Option<ContextSize> {
        let tokens = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
        match self {
            Self::Keep => None,
            Self::Measured { usage, window } => Some(ContextSize {
                used: Some(tokens(usage.context())),
                window: window.map(tokens),
            }),
            Self::Cleared => Some(ContextSize::default()),
        }
    }
}

#[derive(FromRow)]
struct MessageRow {
    id: i64,
    role: String,
    content: String,
    usage: Option<String>,
    served_by: Option<String>,
    created_at: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Message {
    pub id: i64,
    /// `user` or `assistant`.
    pub role: String,
    /// Content blocks, e.g. `[{"type": "text", "text": "..."}]`, as in the provider API. A reply
    /// may have `thinking` and `tool_use` blocks, and a user message may hold only the
    /// `tool_result`s of the reply before it.
    pub content: Value,
    /// The tokens a reply took, when its provider said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
    /// What answered a reply: its provider and model, and the route and the auto model's tier
    /// when it went through them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub served_by: Option<ServedBy>,
    created_at: String,
}

impl Message {
    /// Another message in its place.
    pub fn with(&self, role: &str, content: Value) -> Self {
        Self { role: role.into(), content, usage: None, served_by: None, ..self.clone() }
    }

    /// Whether it holds results of the calls of the reply before it.
    fn holds_tool_results(&self) -> bool {
        self.role == "user"
            && self.content.as_array().is_some_and(|blocks| {
                blocks.iter().any(|block| block["type"] == "tool_result")
            })
    }
}

impl TryFrom<MessageRow> for Message {
    type Error = ApiError;

    fn try_from(row: MessageRow) -> Result<Self, ApiError> {
        Ok(Self {
            id: row.id,
            role: row.role,
            content: serde_json::from_str(&row.content).map_err(ApiError::internal)?,
            usage: match row.usage {
                Some(usage) => Some(serde_json::from_str(&usage).map_err(ApiError::internal)?),
                None => None,
            },
            served_by: match row.served_by {
                Some(served) => Some(serde_json::from_str(&served).map_err(ApiError::internal)?),
                None => None,
            },
            created_at: row.created_at,
        })
    }
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/sessions", get(list).post(create))
        .route("/sessions/{id}", patch(update).delete(delete))
        .route("/sessions/{id}/messages", get(messages).post(send))
        .route("/sessions/{id}/compact", post(compact))
        .route("/sessions/{id}/events", get(events))
        .route("/sessions/{id}/stop", post(stop))
        .route("/sessions/{id}/approval", post(approval))
}

async fn list(user: User, State(state): State<AppState>) -> Result<Json<Vec<Session>>, ApiError> {
    let sessions: Vec<Session> = sqlx::query_as(concat!(
        "SELECT ",
        session_columns!(),
        " FROM sessions WHERE user_id = ? ORDER BY updated_at DESC, id DESC"
    ))
    .bind(user.0)
    .fetch_all(&state.db)
    .await?;
    let sessions = sessions.into_iter().map(|session| session.with_run(&state.runs));
    Ok(Json(sessions.collect()))
}

#[derive(Deserialize)]
struct CreateSession {
    title: String,
    #[serde(default)]
    folder_id: Option<i64>,
    #[serde(flatten)]
    model: ModelChoice,
    #[serde(default)]
    approvals: Option<String>,
    /// As the settings say when left out.
    #[serde(default)]
    work_in_branches: Option<bool>,
    /// Kept until deleted; else temporary, deleted after a while without activity.
    #[serde(default)]
    saved: bool,
}

async fn create(
    user: User,
    State(state): State<AppState>,
    Json(body): Json<CreateSession>,
) -> Result<(StatusCode, Json<Session>), ApiError> {
    let new = NewSession {
        folder: body.folder_id,
        title: &body.title,
        model: body.model,
        approvals: body.approvals.as_deref().unwrap_or("normal"),
        work_in_branches: body.work_in_branches,
        saved: body.saved,
    };
    let session = insert(&state, user, new).await?;
    Ok((StatusCode::CREATED, Json(session)))
}

/// A session to make.
pub struct NewSession<'a> {
    /// At the top of the tree without one.
    pub folder: Option<i64>,
    pub title: &'a str,
    pub model: ModelChoice,
    pub approvals: &'a str,
    /// As the settings say when it's `None`.
    pub work_in_branches: Option<bool>,
    /// Else it's temporary.
    pub saved: bool,
}

/// Makes a session of the user's, checked as the page's would be.
pub async fn insert(
    state: &AppState,
    user: User,
    new: NewSession<'_>,
) -> Result<Session, ApiError> {
    let NewSession { folder, title, model, approvals, work_in_branches, saved } = new;
    let title = validate_title(title)?;
    if let Some(folder) = folder {
        folders::ensure_owned(&state.db, user, folder).await?;
    }
    let model = validate_model(model)?;
    let approvals = validate_approvals(approvals)?;
    Ok(sqlx::query_as(concat!(
        "INSERT INTO sessions (user_id, folder_id, title, provider, model, effort, approvals,
             work_in_branches, saved_at)
         VALUES (?, ?, ?, ?, ?, ?, ?,
             COALESCE(?, (SELECT work_in_branches FROM settings WHERE id = 1)),
             CASE WHEN ? THEN strftime('%Y-%m-%dT%H:%M:%fZ', 'now') END)
         RETURNING ",
        session_columns!()
    ))
    .bind(user.0)
    .bind(folder)
    .bind(title)
    .bind(model.provider)
    .bind(model.model)
    .bind(model.effort)
    .bind(approvals)
    .bind(work_in_branches)
    .bind(saved)
    .fetch_one(&state.db)
    .await?)
}

/// Makes a subagent of the user's session `parent`, started by its tool call `call`: in the same
/// folder, with the same approvals, answering with the model given. One that knows the parent's
/// conversation up to the message `branch_at` keeps the parent's phase, as the same model of an auto
/// model must answer it.
pub async fn insert_subagent(
    state: &AppState,
    user: User,
    parent: i64,
    call: &str,
    title: &str,
    model: ModelChoice,
    branch_at: Option<i64>,
) -> Result<Session, ApiError> {
    let title = validate_title(title)?;
    let model = validate_model(model)?;
    // One statement, as reading the parent first and writing after could fail on a database
    // another run wrote to meanwhile.
    let session = sqlx::query_as(concat!(
        "INSERT INTO sessions (user_id, folder_id, title, provider, model, effort, approvals,
             parent_id, parent_call, branch_at, phase)
         SELECT user_id, folder_id, ?1, ?2, ?3, ?4, approvals, id, ?5, ?6,
             CASE WHEN ?6 IS NOT NULL THEN phase END
         FROM sessions WHERE id = ?7 AND user_id = ?8
         RETURNING ",
        session_columns!()
    ))
    .bind(title)
    .bind(model.provider)
    .bind(model.model)
    .bind(model.effort)
    .bind(call)
    .bind(branch_at)
    .bind(parent)
    .bind(user.0)
    .fetch_optional(&state.db)
    .await?;
    session.ok_or(ApiError::NotFound)
}

/// A session of the user's, as the list has it; not found unless it's theirs.
pub async fn get_owned(state: &AppState, user: User, id: i64) -> Result<Session, ApiError> {
    let mut conn = state.db.acquire().await?;
    ensure_owned(&mut *conn, user, id).await?;
    Ok(fetch(&mut *conn, id).await?.with_run(&state.runs))
}

#[derive(Deserialize)]
struct UpdateSession {
    #[serde(default)]
    title: Option<String>,
    /// `null` moves the session out of its folder, to the top of the tree.
    #[serde(default)]
    folder_id: Patch<i64>,
    /// Replaces the whole choice when any of it is given.
    #[serde(flatten)]
    model: ModelChoice,
    /// Taken by the next message's run.
    #[serde(default)]
    approvals: Option<String>,
    /// Taken by the next message's run too. A subagent has no such switch.
    #[serde(default)]
    work_in_branches: Option<bool>,
    /// Saves the session, or makes it temporary again. A new title or a folder saves it too, unless
    /// this says otherwise.
    #[serde(default)]
    saved: Option<bool>,
}

async fn update(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<UpdateSession>,
) -> Result<Json<Session>, ApiError> {
    let mut tx = state.db.begin().await?;
    ensure_owned(&mut *tx, user, id).await?;
    // Naming a session by hand, or putting it in a folder, is keeping it. Going back to the top of
    // the tree doesn't unsave it.
    let mut saved = None;
    if let Some(title) = &body.title {
        sqlx::query("UPDATE sessions SET title = ? WHERE id = ?")
            .bind(validate_title(title)?)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        saved = Some(true);
    }
    if let Patch::Set(folder) = body.folder_id {
        if let Some(folder) = folder {
            folders::ensure_owned(&mut *tx, user, folder).await?;
            saved = Some(true);
        }
        sqlx::query("UPDATE sessions SET folder_id = ? WHERE id = ?")
            .bind(folder)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    if let Some(saved) = body.saved.or(saved) {
        // Saving a saved session again keeps when it was first saved.
        sqlx::query(
            "UPDATE sessions SET saved_at = CASE WHEN ? \
             THEN COALESCE(saved_at, strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) END WHERE id = ?",
        )
        .bind(saved)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    }
    if let Some(approvals) = &body.approvals {
        sqlx::query("UPDATE sessions SET approvals = ? WHERE id = ?")
            .bind(validate_approvals(approvals)?)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    if let Some(on) = body.work_in_branches {
        let changed = sqlx::query(
            "UPDATE sessions SET work_in_branches = ? WHERE id = ? AND parent_id IS NULL",
        )
        .bind(on)
        .bind(id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if changed == 0 {
            return Err(ApiError::BadRequest(
                "a subagent can't work in branches: it starts no subagents".into(),
            ));
        }
        if !on {
            runs::forget_open_work(&mut tx, id).await?;
            state.runs.stop_folding(id);
        }
    }
    let ModelChoice {
        provider,
        model,
        effort,
    } = &body.model;
    if provider.is_some() || model.is_some() || effort.is_some() {
        let model = validate_model(body.model)?;
        sqlx::query("UPDATE sessions SET provider = ?, model = ?, effort = ? WHERE id = ?")
            .bind(model.provider)
            .bind(model.model)
            .bind(model.effort)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    let session = fetch(&mut *tx, id).await?;
    tx.commit().await?;
    Ok(Json(session.with_run(&state.runs)))
}

async fn delete(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    remove(&state, user, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Deletes the user's session with its messages and its subagents, and stops their runs.
pub async fn remove(state: &AppState, user: User, id: i64) -> Result<(), ApiError> {
    let mut tx = state.db.begin().await?;
    // The subagents first, to know which runs to stop (the cascade would delete them anyway).
    // Writing first also keeps the transaction from failing on another run's write meanwhile.
    let subagents: Vec<i64> =
        sqlx::query_scalar("DELETE FROM sessions WHERE parent_id = ? AND user_id = ? RETURNING id")
            .bind(id)
            .bind(user.0)
            .fetch_all(&mut *tx)
            .await?;
    let deleted = sqlx::query("DELETE FROM sessions WHERE id = ? AND user_id = ?")
        .bind(id)
        .bind(user.0)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if deleted == 0 {
        return Err(ApiError::NotFound);
    }
    tx.commit().await?;
    // A run of a deleted session has nowhere to put its reply. Stopping the session's run stops
    // its subagents' too, but they may also run without it (a message sent to one).
    state.runs.stop(id);
    state.runs.stop_folding(id);
    state.runs.voices.forget(id);
    for subagent in subagents {
        state.runs.stop(subagent);
        state.runs.voices.forget(subagent);
    }
    Ok(())
}

/// Deletes the temporary sessions that have been inactive for longer than the settings keep them,
/// as their users would ([`remove`]), with their subagents, queued messages and drafts. A session
/// with a run going on (its own or a subagent's), a call waiting for approval or queued messages is
/// left alone. Says how many went.
pub async fn remove_expired(state: &AppState) -> Result<usize, ApiError> {
    let expired: Vec<(i64, i64)> = sqlx::query_as(concat!(
        "SELECT id, user_id FROM sessions
         WHERE saved_at IS NULL AND parent_id IS NULL
           AND ",
        last_active!(),
        " < strftime('%Y-%m-%dT%H:%M:%fZ', 'now',
               '-' || (SELECT temporary_session_days FROM settings WHERE id = 1) || ' days')
           AND NOT EXISTS (SELECT 1 FROM queued_messages WHERE session_id = sessions.id)"
    ))
    .fetch_all(&state.db)
    .await?;
    let mut removed = 0;
    for (id, user) in expired {
        let subagents: Vec<i64> = sqlx::query_scalar("SELECT id FROM sessions WHERE parent_id = ?")
            .bind(id)
            .fetch_all(&state.db)
            .await?;
        let busy = |id: i64| state.runs.is_running(id) || state.runs.is_waiting(id);
        if busy(id) || subagents.into_iter().any(busy) {
            continue;
        }
        match remove(state, User(user), id).await {
            Ok(()) => removed += 1,
            // Deleted meanwhile.
            Err(ApiError::NotFound) => {}
            Err(err) => return Err(err),
        }
    }
    Ok(removed)
}

/// Which messages to give: with any of these set, a page of them (see [`load_page`]). Taken as
/// strings, so that a bad value gets the API's own error.
#[derive(Deserialize)]
struct PageQuery {
    limit: Option<String>,
    before: Option<String>,
    after: Option<String>,
}

/// A page of a session's messages, oldest first.
#[derive(Serialize)]
struct Page {
    messages: Vec<Message>,
    /// Whether the range asked for has older messages than the page.
    has_more: bool,
}

/// The session's messages: every one, oldest first, without parameters; a [`Page`] with `limit`,
/// `before` or `after`.
async fn messages(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<PageQuery>,
) -> Result<Response, ApiError> {
    ensure_owned(&state.db, user, id).await?;
    if query.limit.is_none() && query.before.is_none() && query.after.is_none() {
        return Ok(Json(load_messages(&state.db, id).await?).into_response());
    }
    let number = |name: &str, value: Option<&str>| -> Result<Option<i64>, ApiError> {
        value
            .map(|value| {
                value
                    .parse()
                    .map_err(|_| ApiError::BadRequest(format!("{name} must be a whole number")))
            })
            .transpose()
    };
    let limit = number("limit", query.limit.as_deref())?.unwrap_or(DEFAULT_PAGE_SIZE);
    if !(1..=MAX_PAGE_SIZE).contains(&limit) {
        return Err(ApiError::BadRequest(format!(
            "limit must be between 1 and {MAX_PAGE_SIZE}"
        )));
    }
    let range = IdRange {
        before: number("before", query.before.as_deref())?,
        after: number("after", query.after.as_deref())?,
    };
    let mut conn = state.db.acquire().await?;
    Ok(Json(load_page(&mut conn, id, range, limit).await?).into_response())
}

/// The ids a page is taken from: below `before` and above `after`, when set.
#[derive(Clone, Copy)]
struct IdRange {
    before: Option<i64>,
    after: Option<i64>,
}

/// The `limit` newest messages in the range, oldest first. A page doesn't start with a message
/// that holds tool results: it goes back to the reply that made the calls, so it can be longer
/// than `limit`. Only `after` stops that, as the caller has the messages up to it.
async fn load_page(
    conn: &mut sqlx::SqliteConnection,
    id: i64,
    range: IdRange,
    limit: i64,
) -> Result<Page, ApiError> {
    let (before, after) = (range.before.unwrap_or(i64::MAX), range.after.unwrap_or(i64::MIN));
    let rows: Vec<MessageRow> = sqlx::query_as(
        "SELECT id, role, content, usage, served_by, created_at FROM messages
         WHERE session_id = ? AND id < ? AND id > ? ORDER BY id DESC LIMIT ?",
    )
    .bind(id)
    .bind(before)
    .bind(after)
    .bind(limit)
    .fetch_all(&mut *conn)
    .await?;
    let mut page = rows
        .into_iter()
        .rev()
        .map(Message::try_from)
        .collect::<Result<VecDeque<_>, _>>()?;
    while let Some(first) = page.front().filter(|first| first.holds_tool_results()) {
        let row: Option<MessageRow> = sqlx::query_as(
            "SELECT id, role, content, usage, served_by, created_at FROM messages
             WHERE session_id = ? AND id < ? AND id > ? ORDER BY id DESC LIMIT 1",
        )
        .bind(id)
        .bind(first.id)
        .bind(after)
        .fetch_optional(&mut *conn)
        .await?;
        match row {
            Some(row) => page.push_front(row.try_into()?),
            None => break,
        }
    }
    let has_more = match page.front() {
        Some(first) => {
            sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM messages WHERE session_id = ? AND id < ? AND id > ?)",
            )
            .bind(id)
            .bind(first.id)
            .bind(after)
            .fetch_one(&mut *conn)
            .await?
        }
        // Nothing in the range at all.
        None => false,
    };
    Ok(Page {
        messages: page.into(),
        has_more,
    })
}

/// The session's messages, oldest first.
pub async fn load_messages<'e>(db: impl SqliteExecutor<'e>, id: i64) -> Result<Vec<Message>, ApiError> {
    let rows: Vec<MessageRow> = sqlx::query_as(
        "SELECT id, role, content, usage, served_by, created_at FROM messages WHERE session_id = ? ORDER BY id",
    )
    .bind(id)
    .fetch_all(db)
    .await?;
    rows.into_iter().map(Message::try_from).collect()
}

/// The session's messages from `first` to `last`.
pub async fn messages_between(
    db: &sqlx::SqlitePool,
    id: i64,
    first: i64,
    last: i64,
) -> Result<Vec<Message>, ApiError> {
    let rows: Vec<MessageRow> = sqlx::query_as(
        "SELECT id, role, content, usage, served_by, created_at FROM messages
         WHERE session_id = ? AND id BETWEEN ? AND ? ORDER BY id",
    )
    .bind(id)
    .bind(first)
    .bind(last)
    .fetch_all(db)
    .await?;
    rows.into_iter().map(Message::try_from).collect()
}

/// The conversation the session's model has: its messages, and for a side job (see `runs/side_job.rs`)
/// its parent's before them, up to the one it branched at. Folded work is as `folds.rs` leaves it.
pub async fn load_conversation(
    conn: &mut sqlx::SqliteConnection,
    id: i64,
) -> Result<Vec<Message>, ApiError> {
    let rows: Vec<MessageRow> = sqlx::query_as(
        "SELECT messages.id, role, content, usage, served_by, messages.created_at
         FROM messages JOIN sessions AS own ON own.id = ?
         WHERE session_id = own.id OR (session_id = own.parent_id AND messages.id <= own.branch_at)
         ORDER BY session_id = own.id, messages.id",
    )
    .bind(id)
    .fetch_all(&mut *conn)
    .await?;
    let messages = rows.into_iter().map(Message::try_from).collect::<Result<Vec<_>, _>>()?;
    let folds = folds::in_conversation(conn, id).await?;
    Ok(folds::view(messages, &folds))
}

/// The session's newest messages, at least `limit` of them if it has that many, oldest first.
pub async fn recent_messages(
    db: &sqlx::SqlitePool,
    id: i64,
    limit: i64,
) -> Result<Vec<Message>, ApiError> {
    let range = IdRange {
        before: None,
        after: None,
    };
    let mut conn = db.acquire().await?;
    Ok(load_page(&mut conn, id, range, limit).await?.messages)
}

/// The summary of the session's last compaction, if it was compacted.
pub async fn last_compaction(
    db: &sqlx::SqlitePool,
    id: i64,
) -> Result<Option<Message>, ApiError> {
    // The text finds the few that may be one (another message may quote it).
    let rows: Vec<MessageRow> = sqlx::query_as(
        "SELECT id, role, content, usage, served_by, created_at FROM messages
         WHERE session_id = ? AND role = 'user' AND content LIKE '%\"compaction\":true%'
         ORDER BY id DESC LIMIT 5",
    )
    .bind(id)
    .fetch_all(db)
    .await?;
    for row in rows {
        let message = Message::try_from(row)?;
        if runs::is_compaction(&message) {
            return Ok(Some(message));
        }
    }
    Ok(None)
}

#[derive(Deserialize)]
struct SendMessage {
    #[serde(default)]
    text: String,
    /// The ids of files in the system's file store the user attached (see `attachments.rs`).
    #[serde(default)]
    files: Vec<String>,
    /// What to answer with, as the page shows it; stored on the session.
    #[serde(flatten)]
    model: ModelChoice,
}

/// Stores the user's message and starts the run that answers it. The response is the run's
/// events: `message` (the stored message), the reply as it comes (`thinking`, `text`), `message`
/// (the stored reply), `error` if it failed, then `done`. Closing it doesn't stop the run.
async fn send(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<SendMessage>,
) -> Result<Response, ApiError> {
    check_message(&body.text, body.files.len())?;
    ensure_owned(&state.db, user, id).await?;
    let files = attachments::resolve(state.tools.api(), &body.files).await?;
    let events = start_turn(&state, user, id, &body.text, files, body.model, Sender::User).await?;
    Ok(runs::sse(events).into_response())
}

/// Refuses a message without text or files, and one with too much text.
pub fn check_message(text: &str, files: usize) -> Result<(), ApiError> {
    let text = text.trim();
    if (text.is_empty() && files == 0) || text.len() > MAX_MESSAGE_LEN {
        return Err(ApiError::BadRequest(format!(
            "a message must have text or files, and at most {MAX_MESSAGE_LEN} bytes of text"
        )));
    }
    Ok(())
}

/// Who a message that starts a run is from, for how it's marked for the page. The model sees each as
/// the user's.
#[derive(Clone, Copy)]
pub enum Sender<'a> {
    User,
    /// Whoever starts a session for the user with its first message, such as an automation. The page
    /// shows it as the user's.
    Starter,
    /// A package, by its name, on the user's behalf.
    Package(&'a str),
    /// The user, by answering the UI with this id and name (see `uis.rs`).
    Ui { id: i64, name: &'a str },
    /// The session's parent, giving it a side job.
    Parent(&'a SideJob),
}

/// Stores a message of the user's in their session and starts the run that answers it, with the
/// model given (which the session keeps). `files` are the blocks of the files attached to it (see
/// `attachments::resolve`), stored after the text. The run's events, as [`send`] describes them.
/// `sender` marks the message for the page.
pub async fn start_turn(
    state: &AppState,
    user: User,
    id: i64,
    text: &str,
    files: Vec<Value>,
    model: ModelChoice,
    sender: Sender<'_>,
) -> Result<impl futures_util::Stream<Item = runs::SseItem> + Send + use<>, ApiError> {
    check_message(text, files.len())?;
    let text = text.trim();
    let model = validate_model(model)?;
    let (Some(provider), Some(model_id)) = (model.provider.clone(), model.model.clone()) else {
        return Err(ApiError::BadRequest("choose a model to send with".into()));
    };
    let effort = model.effort.as_deref().and_then(Effort::parse);

    let mut tx = state.db.begin().await?;
    // Writing first, so the transaction holds the write lock from the start: one that read first
    // couldn't write after another run wrote meanwhile.
    let updated = sqlx::query(
        "UPDATE sessions SET provider = ?, model = ?, effort = ? WHERE id = ? AND user_id = ?",
    )
    .bind(&model.provider)
    .bind(&model.model)
    .bind(&model.effort)
    .bind(id)
    .bind(user.0)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if updated == 0 {
        return Err(ApiError::NotFound);
    }
    // Dropping the transaction undoes the model's change.
    if state.runs.is_running(id) {
        return Err(already_running());
    }
    let session = fetch(&mut *tx, id).await?;
    let approvals = session.approvals.clone();
    let earlier = load_conversation(&mut tx, id).await?;
    let mut content = Vec::new();
    if !text.is_empty() {
        let mut block = json!({ "type": "text", "text": text });
        match sender {
            Sender::User | Sender::Starter | Sender::Parent(_) => {}
            Sender::Package(package) => block[WATCHDOG] = json!(package),
            Sender::Ui { id, name } => block[UI_ANSWER] = json!({ "id": id, "ui": name }),
        }
        content.push(block);
    }
    content.extend(files);
    if approvals_in_effect(&earlier) != approvals {
        content.insert(0, approvals_note(&approvals));
    }
    let from_user = matches!(sender, Sender::User | Sender::Ui { .. });
    let mut setup = None;
    if let Sender::Parent(job) = sender {
        // The results of the parent's calls have to come first.
        content = [job.opening(id), content].concat();
        setup = Some(Arc::clone(&job.setup));
    }
    let sent = insert_message(&mut *tx, id, "user", &Value::Array(content), None, None).await?;
    if session.work_in_branches && session.open_from.is_none() {
        sqlx::query("UPDATE sessions SET open_from = ? WHERE id = ?")
            .bind(sent.id)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    // The user said something: what they were asked before can still be answered, but isn't waited
    // for any more.
    uis::stop_waiting(&mut *tx, id).await?;
    touch(&mut *tx, id, &sent.created_at).await?;
    tx.commit().await?;
    let messages = [earlier, vec![sent.clone()]].concat();

    let request = runs::Request {
        session: id,
        parent: session.parent_id,
        side_job: session.branch_at.is_some(),
        who: Who::of(&session),
        setup,
        user: user.0,
        unattended: !from_user || session.parent_id.is_some(),
        provider,
        model: model_id,
        effort,
        messages,
        kind: runs::Kind::Reply,
    };
    state
        .runs
        .start(state.run_context(), request, RunEvent::Message(sent.into()))
        .ok_or_else(already_running)
}

/// Adds a note to the user's session for them to read, without starting a run: a reminder needn't
/// cost a model call. It's stored on the user's side, marked with the package that added it
/// (empty when the call didn't name one); the model sees it with the next message. 409 while a run
/// goes on, whose messages it would come between.
pub async fn add_note(
    state: &AppState,
    user: User,
    id: i64,
    text: &str,
    package: &str,
) -> Result<Message, ApiError> {
    check_message(text, 0)?;
    let mut tx = state.db.begin().await?;
    // Writing first, as in `start_turn`, so a run can't start in between unseen.
    let updated = sqlx::query(
        "UPDATE sessions SET updated_at = updated_at WHERE id = ? AND user_id = ?",
    )
    .bind(id)
    .bind(user.0)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if updated == 0 {
        return Err(ApiError::NotFound);
    }
    if state.runs.is_running(id) {
        return Err(already_running());
    }
    let content = json!([{ "type": "text", "text": text.trim(), NOTE: package }]);
    let note = insert_message(&mut *tx, id, "user", &content, None, None).await?;
    touch(&mut *tx, id, &note.created_at).await?;
    tx.commit().await?;
    Ok(note)
}

/// A session of the user's: its title and messages, for reading it back. Not found unless it's
/// theirs.
pub async fn transcript(
    db: &sqlx::SqlitePool,
    user: User,
    id: i64,
) -> Result<(String, Vec<Message>), ApiError> {
    let mut conn = db.acquire().await?;
    ensure_owned(&mut *conn, user, id).await?;
    let title = fetch(&mut *conn, id).await?.title;
    Ok((title, load_messages(&mut *conn, id).await?))
}

/// The title of a session of the user's.
pub async fn title_of(db: &sqlx::SqlitePool, user: User, id: i64) -> Result<String, ApiError> {
    sqlx::query_scalar("SELECT title FROM sessions WHERE id = ? AND user_id = ?")
        .bind(id)
        .bind(user.0)
        .fetch_optional(db)
        .await?
        .ok_or(ApiError::NotFound)
}

/// The model the session answers with, as it was last chosen; not found unless it's the user's.
pub async fn model_of(db: &sqlx::SqlitePool, user: User, id: i64) -> Result<ModelChoice, ApiError> {
    let mut conn = db.acquire().await?;
    ensure_owned(&mut *conn, user, id).await?;
    Ok(fetch(&mut *conn, id).await?.model)
}

/// Whether the session has a run, and whether it waits for the user (see [`Session`]).
pub async fn run_state(state: &AppState, id: i64) -> Result<(bool, bool), ApiError> {
    // First: what a run leaves waiting is kept before it's let go.
    let running = state.runs.is_running(id);
    let ui_waiting = uis::is_waiting(&state.db, id).await?;
    Ok((running, is_waiting(&state.runs, id, running, ui_waiting)))
}

/// How a session's last run ended: its name (see [`runs::Outcome::name`]) and the error's text. Both
/// `None` while it has never run, and while a run goes on.
pub async fn last_end(
    db: &sqlx::SqlitePool,
    id: i64,
) -> Result<(Option<String>, Option<String>), ApiError> {
    let (end, error): (Option<String>, Option<String>) =
        sqlx::query_as("SELECT last_end, last_error FROM sessions WHERE id = ?")
            .bind(id)
            .fetch_optional(db)
            .await?
            .ok_or(ApiError::NotFound)?;
    Ok(match end {
        Some(end) if end != RUNNING => (Some(end), error),
        _ => (None, None),
    })
}

/// Notes that a run of the session started. Not being able to is logged, not fatal: the run goes
/// on.
pub async fn record_start(db: &sqlx::SqlitePool, session: i64) {
    set_last_end(db, session, RUNNING, None).await;
}

/// Keeps how the session's run ended.
pub async fn record_end(db: &sqlx::SqlitePool, session: i64, end: &runs::Outcome) {
    set_last_end(db, session, end.name(), end.error()).await;
}

async fn set_last_end(db: &sqlx::SqlitePool, session: i64, end: &str, error: Option<&str>) {
    let result = sqlx::query(
        "UPDATE sessions SET last_end = ?, last_error = ?, \
         last_end_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE id = ?",
    )
        .bind(end)
        .bind(error)
        .bind(session)
        .execute(db)
        .await;
    if let Err(err) = result {
        tracing::error!(?err, session, end, "couldn't keep how a run ended");
    }
}

/// Runs are kept in memory, so the ones that went on when the agent stopped were cut off: they
/// ended with an error.
pub async fn mark_cut_off(db: &sqlx::SqlitePool) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE sessions SET last_end = 'error', last_error = ?, \
         last_end_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE last_end = ?",
    )
        .bind("the agent restarted while it ran")
        .bind(RUNNING)
        .execute(db)
        .await?;
    Ok(())
}

/// The model the user sent with last, in any session: what the page would offer first.
pub async fn last_model(db: &sqlx::SqlitePool, user: User) -> Result<ModelChoice, ApiError> {
    Ok(sqlx::query_as(
        "SELECT provider, model, effort FROM sessions
         WHERE user_id = ? AND provider IS NOT NULL AND model IS NOT NULL
         ORDER BY updated_at DESC, id DESC LIMIT 1",
    )
    .bind(user.0)
    .fetch_optional(db)
    .await?
    .unwrap_or_default())
}

#[derive(Deserialize)]
struct Compact {
    /// What the summary should keep or focus on, e.g. "the open bugs".
    #[serde(default)]
    instructions: Option<String>,
    /// What writes the summary, as the page shows it; stored on the session.
    #[serde(flatten)]
    model: ModelChoice,
}

/// Starts a run that compacts the session: the model writes a summary of the conversation, and
/// from then on gets that instead of the messages before it, which stay for the page. The response
/// is the run's events: `compacting`, `message` (the stored summary) or `error`, then `done`.
async fn compact(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<Compact>,
) -> Result<Response, ApiError> {
    let events = start_compact(&state, user, id, body.instructions.as_deref(), body.model).await?;
    Ok(runs::sse(events).into_response())
}

/// Starts a run that compacts the user's session (see [`compact`]), with the model given (which
/// the session keeps) and what the summary should focus on. The run's events, as [`compact`]
/// describes them.
pub async fn start_compact(
    state: &AppState,
    user: User,
    id: i64,
    instructions: Option<&str>,
    model: ModelChoice,
) -> Result<impl futures_util::Stream<Item = runs::SseItem> + Send + use<>, ApiError> {
    let instructions = instructions.map(str::trim).filter(|text| !text.is_empty());
    if instructions.is_some_and(|text| text.len() > MAX_MESSAGE_LEN) {
        return Err(ApiError::BadRequest(format!(
            "instructions must be at most {MAX_MESSAGE_LEN} bytes"
        )));
    }
    let model = validate_model(model)?;
    let (Some(provider), Some(model_id)) = (model.provider.clone(), model.model.clone()) else {
        return Err(ApiError::BadRequest("choose a model to compact with".into()));
    };
    let effort = model.effort.as_deref().and_then(Effort::parse);

    let mut tx = state.db.begin().await?;
    // Writing first, as in `start_turn`; dropping the transaction undoes it.
    let updated = sqlx::query(
        "UPDATE sessions SET provider = ?, model = ?, effort = ? WHERE id = ? AND user_id = ?",
    )
    .bind(&model.provider)
    .bind(&model.model)
    .bind(&model.effort)
    .bind(id)
    .bind(user.0)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if updated == 0 {
        return Err(ApiError::NotFound);
    }
    if state.runs.is_running(id) {
        return Err(already_running());
    }
    let session = fetch(&mut *tx, id).await?;
    let messages = load_conversation(&mut tx, id).await?;
    if !runs::has_news(&messages) {
        return Err(ApiError::BadRequest(
            "there's nothing to compact: nothing was said since the last summary".into(),
        ));
    }
    tx.commit().await?;

    let request = runs::Request {
        session: id,
        parent: session.parent_id,
        side_job: session.branch_at.is_some(),
        who: Who::of(&session),
        setup: None,
        user: user.0,
        unattended: false,
        provider,
        model: model_id,
        effort,
        messages,
        kind: runs::Kind::Compact {
            instructions: instructions.map(str::to_owned),
        },
    };
    state
        .runs
        .start(state.run_context(), request, RunEvent::Compacting)
        .ok_or_else(already_running)
}

/// The session's run from where it is, for a page opened while it goes on; just `done` when
/// there's none.
async fn events(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Response, ApiError> {
    ensure_owned(&state.db, user, id).await?;
    Ok(runs::sse(state.runs.attach(id)).into_response())
}

/// Stops the session's run; what it said so far is kept.
async fn stop(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    ensure_owned(&state.db, user, id).await?;
    state.runs.stop(id);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Approval {
    /// The id of the tool call that waits.
    call: String,
    approve: bool,
    /// When declining: what to do instead, stored as the user's message.
    #[serde(default)]
    message: Option<String>,
}

/// Answers the tool call the session's run waits on; the run goes on, and its events say how.
async fn approval(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<Approval>,
) -> Result<StatusCode, ApiError> {
    ensure_owned(&state.db, user, id).await?;
    let message = body.message.as_deref().map(str::trim).filter(|text| !text.is_empty());
    if message.is_some_and(|text| text.len() > MAX_MESSAGE_LEN) {
        return Err(ApiError::BadRequest(format!(
            "a message must be 1-{MAX_MESSAGE_LEN} bytes"
        )));
    }
    let decision = if body.approve {
        runs::Decision::Approve
    } else {
        runs::Decision::Decline {
            message: message.map(str::to_owned),
        }
    };
    if !state.runs.decide(id, &body.call, decision) {
        return Err(ApiError::Conflict("that call doesn't wait for an answer".into()));
    }
    Ok(StatusCode::NO_CONTENT)
}

pub fn already_running() -> ApiError {
    ApiError::Conflict("a reply is still on the way".into())
}

/// Stores a message of a run (a reply, with what answered it, tool results or a summary) and marks
/// the session's activity and how full its context is.
pub async fn store_message(
    db: &sqlx::SqlitePool,
    session: i64,
    role: &str,
    content: &Value,
    context: ContextChange,
    served_by: Option<&ServedBy>,
) -> Result<Message, ApiError> {
    let usage = match context {
        ContextChange::Measured { usage, .. } => Some(usage),
        ContextChange::Keep | ContextChange::Cleared => None,
    };
    let mut tx = db.begin().await?;
    let reply =
        insert_message(&mut *tx, session, role, content, usage.as_ref(), served_by).await?;
    touch(&mut *tx, session, &reply.created_at).await?;
    if let Some(size) = context.size() {
        sqlx::query("UPDATE sessions SET context_used = ?, context_window = ? WHERE id = ?")
            .bind(size.used)
            .bind(size.window)
            .bind(session)
            .execute(&mut *tx)
            .await?;
    }
    if let ContextChange::Cleared = context {
        // The model has the summary instead.
        runs::forget_open_work(&mut tx, session).await?;
    }
    tx.commit().await?;
    Ok(reply)
}

/// How full the session's context is (see [`ContextSize`]).
pub async fn context_size(db: &sqlx::SqlitePool, id: i64) -> Result<ContextSize, ApiError> {
    sqlx::query_as("SELECT context_used, context_window FROM sessions WHERE id = ?")
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or(ApiError::NotFound)
}

/// Notes that the session's model gets about this many tokens more than its last reply measured, or
/// less: its [`ContextSize`] then. One that isn't known stays so, and when more would go than was
/// measured (the tokens are an estimate), it's unknown until the next reply.
pub async fn grow_context<'e>(
    db: impl SqliteExecutor<'e>,
    id: i64,
    tokens: i64,
) -> Result<ContextSize, ApiError> {
    Ok(sqlx::query_as(
        "UPDATE sessions SET context_used = nullif(max(context_used + ?, 0), 0) WHERE id = ?
         RETURNING context_used, context_window",
    )
    .bind(tokens)
    .bind(id)
    .fetch_one(db)
    .await?)
}

/// The session's last activity, which orders the list.
async fn touch<'e>(db: impl SqliteExecutor<'e>, session: i64, at: &str) -> Result<(), ApiError> {
    sqlx::query("UPDATE sessions SET updated_at = ? WHERE id = ?")
        .bind(at)
        .bind(session)
        .execute(db)
        .await?;
    Ok(())
}

async fn insert_message<'e>(
    db: impl SqliteExecutor<'e>,
    session: i64,
    role: &str,
    content: &Value,
    usage: Option<&Usage>,
    served_by: Option<&ServedBy>,
) -> Result<Message, ApiError> {
    let content = content.to_string();
    let usage = usage.map(|usage| serde_json::to_string(usage).expect("usage serializes"));
    let served_by = served_by.map(|served| serde_json::to_string(served).expect("it serializes"));
    let row: MessageRow = sqlx::query_as(
        "INSERT INTO messages (session_id, role, content, usage, served_by) VALUES (?, ?, ?, ?, ?)
         RETURNING id, role, content, usage, served_by, created_at",
    )
    .bind(session)
    .bind(role)
    .bind(content)
    .bind(usage)
    .bind(served_by)
    .fetch_one(db)
    .await?;
    row.try_into()
}

async fn fetch<'e>(db: impl SqliteExecutor<'e>, id: i64) -> Result<Session, ApiError> {
    Ok(sqlx::query_as(concat!(
        "SELECT ",
        session_columns!(),
        " FROM sessions WHERE id = ?"
    ))
    .bind(id)
    .fetch_one(db)
    .await?)
}

/// Not found unless the session exists and is the user's.
pub async fn ensure_owned<'e>(
    db: impl SqliteExecutor<'e>,
    user: User,
    id: i64,
) -> Result<(), ApiError> {
    sqlx::query("SELECT 1 FROM sessions WHERE id = ? AND user_id = ?")
        .bind(id)
        .bind(user.0)
        .fetch_optional(db)
        .await?
        .map(|_| ())
        .ok_or(ApiError::NotFound)
}

/// A provider and a model come together; an effort only with them. They aren't checked against
/// what the providers offer now: a provider may be away for a while, and the page falls back to
/// what's there.
pub fn validate_model(choice: ModelChoice) -> Result<ModelChoice, ApiError> {
    let id = |value: &Option<String>| {
        value.as_deref().is_none_or(|id| {
            !id.is_empty() && id.len() <= MAX_ID_LEN && !id.chars().any(char::is_control)
        })
    };
    let valid = id(&choice.provider)
        && id(&choice.model)
        && choice.provider.is_some() == choice.model.is_some()
        && (choice.effort.is_none() || choice.model.is_some())
        && choice
            .effort
            .as_deref()
            .is_none_or(|effort| Effort::parse(effort).is_some());
    if !valid {
        return Err(ApiError::BadRequest(
            "invalid model: give a provider and a model, and optionally an effort level".into(),
        ));
    }
    Ok(choice)
}

/// The approvals the conversation was told about last: the latest note's, else normal (what the
/// system prompt says when nothing was chosen).
fn approvals_in_effect(messages: &[Message]) -> &str {
    messages
        .iter()
        .rev()
        .filter(|message| message.role == "user")
        .flat_map(|message| message.content.as_array().into_iter().flatten())
        .find_map(|block| block[APPROVALS_NOTE].as_str())
        .unwrap_or("normal")
}

/// Tells the model in the conversation that the session's approvals changed. The system prompt
/// says it too, but a model tends to go on as the calls before it did. Stored as a text block of
/// the user's message, marked with the level, so the page shows it as a note.
fn approvals_note(approvals: &str) -> Value {
    let text = format!(
        "[The user set approvals to {approvals} from here on. Follow the approval rules in your \
         instructions for every call, also where earlier calls in this conversation were handled \
         differently.]"
    );
    json!({ "type": "text", "text": text, APPROVALS_NOTE: approvals })
}

fn validate_approvals(approvals: &str) -> Result<&str, ApiError> {
    match runs::Approvals::parse(approvals) {
        Some(_) => Ok(approvals),
        None => Err(ApiError::BadRequest(
            "invalid approvals: must be normal or relaxed".into(),
        )),
    }
}

fn validate_title(title: &str) -> Result<&str, ApiError> {
    let title = title.trim();
    if title.is_empty()
        || title.chars().count() > MAX_TITLE_LEN
        || title.chars().any(char::is_control)
    {
        return Err(ApiError::BadRequest(format!(
            "invalid title: must be 1-{MAX_TITLE_LEN} characters on one line"
        )));
    }
    Ok(title)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(content: Value) -> Message {
        Message {
            id: 0,
            role: "user".into(),
            content,
            usage: None,
            served_by: None,
            created_at: String::new(),
        }
    }

    #[test]
    fn finds_the_approvals_in_effect() {
        assert_eq!(approvals_in_effect(&[]), "normal");
        let text = user(json!([{ "type": "text", "text": "hi" }]));
        let relaxed = user(json!([approvals_note("relaxed"), { "type": "text", "text": "go" }]));
        let normal = user(json!([approvals_note("normal")]));
        assert_eq!(approvals_in_effect(std::slice::from_ref(&text)), "normal");
        assert_eq!(approvals_in_effect(&[relaxed.clone(), text.clone()]), "relaxed");
        assert_eq!(approvals_in_effect(&[relaxed, normal, text]), "normal");
    }

    mod paging {
        use axum::http::StatusCode;
        use serde_json::{Value, json};

        use super::super::{ContextChange, store_message};
        use crate::automations::tests::Agent;

        /// A session of user 1's.
        async fn session(agent: &Agent) -> i64 {
            let body = json!({ "title": "paged" });
            let (code, made) = agent.call("POST", "/sessions", Some(1), Some(body)).await;
            assert_eq!(code, StatusCode::CREATED, "{made}");
            made["id"].as_i64().unwrap()
        }

        /// Stores a message in the session; its id.
        async fn add(agent: &Agent, session: i64, role: &str, content: Value) -> i64 {
            store_message(&agent.db, session, role, &content, ContextChange::Keep, None)
                .await
                .unwrap()
                .id
        }

        fn text(text: &str) -> Value {
            json!([{ "type": "text", "text": text }])
        }

        fn call(id: &str) -> Value {
            json!([{ "type": "tool_use", "id": id, "name": "shared_list", "input": {} }])
        }

        fn result(id: &str) -> Value {
            json!([{ "type": "tool_result", "tool_use_id": id, "content": [] }])
        }

        /// The page at `query`, as ids, and whether it has more.
        async fn page(agent: &Agent, session: i64, query: &str) -> (Vec<i64>, bool) {
            let path = format!("/sessions/{session}/messages?{query}");
            let (code, page) = agent.call("GET", &path, Some(1), None).await;
            assert_eq!(code, StatusCode::OK, "{page}");
            let ids = page["messages"]
                .as_array()
                .unwrap()
                .iter()
                .map(|message| message["id"].as_i64().unwrap())
                .collect();
            (ids, page["has_more"].as_bool().unwrap())
        }

        async fn status(agent: &Agent, session: i64, query: &str) -> StatusCode {
            let path = format!("/sessions/{session}/messages?{query}");
            agent.call("GET", &path, Some(1), None).await.0
        }

        #[tokio::test]
        async fn pages_back_to_the_first_message() {
            let agent = Agent::new().await;
            let id = session(&agent).await;
            let mut ids = Vec::new();
            for n in 0..120 {
                let role = if n % 2 == 0 { "user" } else { "assistant" };
                ids.push(add(&agent, id, role, text(&format!("message {n}"))).await);
            }

            // Without parameters: every message, as a bare array.
            let all = agent.messages(id).await;
            let all: Vec<i64> = all.iter().map(|m| m["id"].as_i64().unwrap()).collect();
            assert_eq!(all, ids);

            // The newest page, then older ones by the first id of the last.
            let (newest, more) = page(&agent, id, "limit=50").await;
            assert_eq!(newest, ids[70..]);
            assert!(more);
            let (middle, more) = page(&agent, id, &format!("limit=50&before={}", newest[0])).await;
            assert_eq!(middle, ids[20..70]);
            assert!(more);
            let (oldest, more) = page(&agent, id, &format!("limit=50&before={}", middle[0])).await;
            assert_eq!(oldest, ids[..20]);
            assert!(!more);
            let (none, more) = page(&agent, id, &format!("limit=50&before={}", oldest[0])).await;
            assert!(none.is_empty());
            assert!(!more);

            // `before` alone takes the default page size of 50.
            let (default, more) = page(&agent, id, &format!("before={}", ids[119])).await;
            assert_eq!(default, ids[69..119]);
            assert!(more);
            // A large limit takes the whole session.
            let (whole, more) = page(&agent, id, "limit=500").await;
            assert_eq!(whole, ids);
            assert!(!more);
        }

        #[tokio::test]
        async fn never_starts_a_page_with_tool_results() {
            let agent = Agent::new().await;
            let id = session(&agent).await;
            let ask = add(&agent, id, "user", text("look")).await;
            let call_a = add(&agent, id, "assistant", call("a")).await;
            let result_a = add(&agent, id, "user", result("a")).await;
            let call_b = add(&agent, id, "assistant", call("b")).await;
            let result_b = add(&agent, id, "user", result("b")).await;
            let answer = add(&agent, id, "assistant", text("done")).await;

            // The newest two would start with b's results: the page takes b's call too.
            let (newest, more) = page(&agent, id, "limit=2").await;
            assert_eq!(newest, [call_b, result_b, answer]);
            assert!(more);
            // The same at the next boundary.
            let (older, more) = page(&agent, id, &format!("limit=1&before={call_b}")).await;
            assert_eq!(older, [call_a, result_a]);
            assert!(more);
            let (first, more) = page(&agent, id, &format!("limit=1&before={call_a}")).await;
            assert_eq!(first, [ask]);
            assert!(!more);

            // Results with text besides them count too.
            let call_c = add(&agent, id, "assistant", call("c")).await;
            let mixed = json!([
                { "type": "tool_result", "tool_use_id": "c", "content": [] },
                { "type": "text", "text": "and this" }
            ]);
            let mixed = add(&agent, id, "user", mixed).await;
            let (newest, more) = page(&agent, id, "limit=1").await;
            assert_eq!(newest, [call_c, mixed]);
            assert!(more);
            // A plain reply needs nothing before it.
            let (newest, _) = page(&agent, id, &format!("limit=1&before={call_c}")).await;
            assert_eq!(newest, [answer]);

            // The extension stays above `after`: what the caller has is never given again.
            let query = format!("limit=1&after={call_b}&before={answer}");
            let (newer, more) = page(&agent, id, &query).await;
            assert_eq!(newer, [result_b]);
            assert!(!more);
            let (newer, more) = page(&agent, id, &format!("limit=5&after={call_b}")).await;
            assert_eq!(newer, [result_b, answer, call_c, mixed]);
            assert!(!more);
        }

        #[tokio::test]
        async fn takes_messages_before_and_after() {
            let agent = Agent::new().await;
            let id = session(&agent).await;
            let mut ids = Vec::new();
            for n in 0..10 {
                ids.push(add(&agent, id, "user", text(&format!("message {n}"))).await);
            }

            // Only what's newer than the caller has.
            let (newer, more) = page(&agent, id, &format!("after={}", ids[6])).await;
            assert_eq!(newer, ids[7..]);
            assert!(!more);
            let (newer, more) = page(&agent, id, &format!("after={}", ids[9])).await;
            assert!(newer.is_empty());
            assert!(!more);
            // With a limit, the newest of them, and more of them older than the page.
            let (newer, more) = page(&agent, id, &format!("after={}&limit=2", ids[3])).await;
            assert_eq!(newer, ids[8..]);
            assert!(more);
            // Between the two.
            let query = format!("after={}&before={}", ids[2], ids[6]);
            let (between, more) = page(&agent, id, &query).await;
            assert_eq!(between, ids[3..6]);
            assert!(!more);
            let query = format!("after={}&before={}&limit=1", ids[2], ids[6]);
            let (between, more) = page(&agent, id, &query).await;
            assert_eq!(between, [ids[5]]);
            assert!(more);
        }

        #[tokio::test]
        async fn pages_an_empty_session() {
            let agent = Agent::new().await;
            let id = session(&agent).await;
            assert!(agent.messages(id).await.is_empty());
            let path = format!("/sessions/{id}/messages?limit=50");
            let (code, body) = agent.call("GET", &path, Some(1), None).await;
            assert_eq!(code, StatusCode::OK);
            assert_eq!(body, json!({ "messages": [], "has_more": false }));
            assert_eq!(page(&agent, id, "before=1").await, (vec![], false));
            assert_eq!(page(&agent, id, "after=0").await, (vec![], false));
        }

        #[tokio::test]
        async fn hides_another_users_session() {
            let agent = Agent::new().await;
            let id = session(&agent).await;
            add(&agent, id, "user", text("mine")).await;
            for query in ["", "?limit=10", "?before=100", "?after=0"] {
                let path = format!("/sessions/{id}/messages{query}");
                let (code, _) = agent.call("GET", &path, Some(2), None).await;
                assert_eq!(code, StatusCode::NOT_FOUND, "{query}");
            }
            let (code, _) = agent
                .call("GET", "/sessions/9999/messages?limit=10", Some(1), None)
                .await;
            assert_eq!(code, StatusCode::NOT_FOUND);
        }

        #[tokio::test]
        async fn refuses_bad_parameters() {
            let agent = Agent::new().await;
            let id = session(&agent).await;
            let bad = [
                "limit=0", "limit=501", "limit=-1", "limit=ten", "limit=", "before=x", "after=1.5",
            ];
            for query in bad {
                assert_eq!(status(&agent, id, query).await, StatusCode::BAD_REQUEST, "{query}");
            }
            assert_eq!(status(&agent, id, "limit=1").await, StatusCode::OK);
            assert_eq!(status(&agent, id, "limit=500").await, StatusCode::OK);
            // Other parameters change nothing: still the bare array.
            let path = format!("/sessions/{id}/messages?page=2");
            let (code, body) = agent.call("GET", &path, Some(1), None).await;
            assert_eq!(code, StatusCode::OK);
            assert_eq!(body, json!([]));
        }
    }

    mod temporary {
        use std::time::Duration;

        use axum::http::StatusCode;
        use serde_json::{Value, json};

        use super::super::remove_expired;
        use crate::automations::tests::Agent;

        /// Makes a session of user 1's from the page; the session.
        async fn create(agent: &Agent, body: Value) -> Value {
            let (code, made) = agent.call("POST", "/sessions", Some(1), Some(body)).await;
            assert_eq!(code, StatusCode::CREATED, "{made}");
            made
        }

        async fn patch(agent: &Agent, id: i64, body: Value) -> Value {
            let path = format!("/sessions/{id}");
            let (code, session) = agent.call("PATCH", &path, Some(1), Some(body)).await;
            assert_eq!(code, StatusCode::OK, "{session}");
            session
        }

        /// Starts a session for user 1 as a package would, whose run answers `text`; its id.
        async fn start(agent: &Agent, text: &str, saved: Option<bool>) -> i64 {
            let mut body = json!({ "user": 1, "title": text, "text": text, "model": "Fake 1" });
            if let Some(saved) = saved {
                body["saved"] = json!(saved);
            }
            let (code, made) = agent.call("POST", "/automations/sessions", None, Some(body)).await;
            assert_eq!(code, StatusCode::CREATED, "{made}");
            made["id"].as_i64().unwrap()
        }

        /// The session as the list has it; null once it's gone.
        async fn listed(agent: &Agent, id: i64) -> Value {
            let (code, list) = agent.call("GET", "/sessions", Some(1), None).await;
            assert_eq!(code, StatusCode::OK, "{list}");
            list.as_array()
                .unwrap()
                .iter()
                .find(|session| session["id"] == id)
                .cloned()
                .unwrap_or(Value::Null)
        }

        fn id(session: &Value) -> i64 {
            session["id"].as_i64().unwrap()
        }

        /// Sets the session's last activity `days` ago, as if nothing had happened in it since.
        async fn age(agent: &Agent, id: i64, days: f64) {
            sqlx::query(
                "UPDATE sessions SET
                     updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ? || ' days'),
                     last_end_at = CASE WHEN last_end_at IS NOT NULL
                         THEN strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ? || ' days') END
                 WHERE id = ?",
            )
            .bind(-days)
            .bind(-days)
            .bind(id)
            .execute(&agent.db)
            .await
            .unwrap();
        }

        /// A subagent of the session, made in the db as a run's `agents_start` would.
        async fn subagent(agent: &Agent, parent: i64) -> i64 {
            sqlx::query_scalar(
                "INSERT INTO sessions (user_id, title, provider, model, parent_id, parent_call)
                 VALUES (1, 'sub', 'fake', 'fake-1', ?, 'call') RETURNING id",
            )
            .bind(parent)
            .fetch_one(&agent.db)
            .await
            .unwrap()
        }

        async fn wait_until(agent: &Agent, id: i64, what: &str) {
            for _ in 0..500 {
                if agent.status(id).await[what] == true {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            panic!("session {id} isn't {what}");
        }

        /// New sessions are temporary unless made saved; saving and unsaving, a new title and a
        /// folder save them, going back to the top doesn't unsave them.
        #[tokio::test]
        async fn saves_and_unsaves() {
            let agent = Agent::new().await;
            let temporary = create(&agent, json!({ "title": "quick question" })).await;
            assert_eq!(temporary["saved_at"], Value::Null);
            // Three days after its last activity, by default.
            let expires: String = sqlx::query_scalar(
                "SELECT strftime('%Y-%m-%dT%H:%M:%fZ', updated_at, '+3 days') FROM sessions
                 WHERE id = ?",
            )
            .bind(id(&temporary))
            .fetch_one(&agent.db)
            .await
            .unwrap();
            assert_eq!(temporary["expires_at"], json!(expires));

            let kept = create(&agent, json!({ "title": "kept", "saved": true })).await;
            assert!(kept["saved_at"].is_string(), "{kept}");
            assert_eq!(kept["expires_at"], Value::Null);

            let id = id(&temporary);
            let saved = patch(&agent, id, json!({ "saved": true })).await;
            assert!(saved["saved_at"].is_string(), "{saved}");
            assert_eq!(saved["expires_at"], Value::Null);
            // Saving again keeps when.
            let again = patch(&agent, id, json!({ "saved": true })).await;
            assert_eq!(again["saved_at"], saved["saved_at"]);
            let unsaved = patch(&agent, id, json!({ "saved": false })).await;
            assert_eq!(unsaved["saved_at"], Value::Null);
            assert_eq!(unsaved["expires_at"], json!(expires));
            // Other changes leave it as it is.
            let relaxed = patch(&agent, id, json!({ "approvals": "relaxed" })).await;
            assert_eq!(relaxed["saved_at"], Value::Null);

            // A title given by hand saves it.
            let renamed = patch(&agent, id, json!({ "title": "worth keeping" })).await;
            assert!(renamed["saved_at"].is_string(), "{renamed}");
            // Unless the same call says otherwise.
            let unsaved = patch(&agent, id, json!({ "title": "not", "saved": false })).await;
            assert_eq!(unsaved["saved_at"], Value::Null);

            // Into a folder saves it; back to the top doesn't unsave it.
            let (code, folder) = agent
                .call("POST", "/folders", Some(1), Some(json!({ "name": "keep" })))
                .await;
            assert_eq!(code, StatusCode::CREATED, "{folder}");
            let moved = patch(&agent, id, json!({ "folder_id": folder["id"] })).await;
            assert!(moved["saved_at"].is_string(), "{moved}");
            let top = patch(&agent, id, json!({ "folder_id": null })).await;
            assert_eq!(top["saved_at"], moved["saved_at"]);
            assert_eq!(top["folder_id"], Value::Null);
            // A temporary session going to the top stays temporary.
            patch(&agent, id, json!({ "saved": false })).await;
            let top = patch(&agent, id, json!({ "folder_id": null })).await;
            assert_eq!(top["saved_at"], Value::Null);

            // Another user's isn't there to save.
            let (code, _) = agent
                .call("PATCH", &format!("/sessions/{id}"), Some(2), Some(json!({ "saved": true })))
                .await;
            assert_eq!(code, StatusCode::NOT_FOUND);
            let (code, _) = agent
                .call("PATCH", &format!("/sessions/{id}"), Some(1), Some(json!({ "saved": "yes" })))
                .await;
            assert_eq!(code, StatusCode::UNPROCESSABLE_ENTITY);
        }

        /// A package's sessions are temporary too, unless it says `saved`.
        #[tokio::test]
        async fn packages_save_what_they_ask_to() {
            let agent = Agent::new().await;
            let temporary = start(&agent, "end", None).await;
            let saved = start(&agent, "end", Some(true)).await;
            agent.ended(temporary).await;
            agent.ended(saved).await;
            let temporary = listed(&agent, temporary).await;
            assert_eq!(temporary["saved_at"], Value::Null);
            assert!(temporary["expires_at"].is_string(), "{temporary}");
            let saved = listed(&agent, saved).await;
            assert!(saved["saved_at"].is_string(), "{saved}");
            assert_eq!(saved["expires_at"], Value::Null);
        }

        /// The cleanup deletes the unsaved sessions inactive for longer than the setting, with
        /// their subagents and queued messages, and leaves the others alone.
        #[tokio::test]
        async fn deletes_unsaved_sessions_inactive_for_too_long() {
            let agent = Agent::new().await;
            let title = |title: &str| json!({ "title": title });

            let expired = id(&create(&agent, title("expired")).await);
            let its_subagent = subagent(&agent, expired).await;
            age(&agent, expired, 4.0).await;
            age(&agent, its_subagent, 4.0).await;

            let recent = id(&create(&agent, title("recent")).await);
            age(&agent, recent, 2.5).await;
            let saved = id(&create(&agent, json!({ "title": "saved", "saved": true })).await);
            age(&agent, saved, 30.0).await;
            // A subagent on its own goes with its parent, which is saved here.
            let lone_subagent = subagent(&agent, saved).await;
            age(&agent, lone_subagent, 30.0).await;

            // A run that ended lately counts as activity.
            let ran = id(&create(&agent, title("ran")).await);
            age(&agent, ran, 4.0).await;
            sqlx::query(
                "UPDATE sessions SET last_end = 'end_turn',
                     last_end_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-1 days') WHERE id = ?",
            )
            .bind(ran)
            .execute(&agent.db)
            .await
            .unwrap();

            let queued = id(&create(&agent, title("queued")).await);
            sqlx::query(
                "INSERT INTO queued_messages (session_id, kind, text, provider, model)
                 VALUES (?, 'message', 'later', 'fake', 'fake-1')",
            )
            .bind(queued)
            .execute(&agent.db)
            .await
            .unwrap();
            age(&agent, queued, 4.0).await;

            let running = start(&agent, "hang", None).await;
            wait_until(&agent, running, "running").await;
            age(&agent, running, 4.0).await;
            let waiting = start(&agent, "approve", None).await;
            wait_until(&agent, waiting, "waiting").await;
            age(&agent, waiting, 4.0).await;
            // A parent whose subagent was sent a message and runs.
            let busy_parent = id(&create(&agent, title("busy parent")).await);
            let busy_subagent = subagent(&agent, busy_parent).await;
            assert_eq!(agent.send(busy_subagent, "hang").await, StatusCode::ACCEPTED);
            wait_until(&agent, busy_subagent, "running").await;
            age(&agent, busy_parent, 4.0).await;
            // A parent whose subagent was at work lately: its clock runs from the subagent's.
            let worked_parent = id(&create(&agent, title("worked parent")).await);
            let worked_subagent = subagent(&agent, worked_parent).await;
            age(&agent, worked_parent, 4.0).await;
            age(&agent, worked_subagent, 1.0).await;
            let parent = listed(&agent, worked_parent).await;
            let child = listed(&agent, worked_subagent).await;
            let expires = parent["expires_at"].as_str().unwrap();
            assert!(expires > parent["updated_at"].as_str().unwrap(), "{parent}");
            assert!(expires > child["updated_at"].as_str().unwrap(), "{parent} {child}");
            let kept_until: String = sqlx::query_scalar(
                "SELECT strftime('%Y-%m-%dT%H:%M:%fZ', updated_at, '+3 days') FROM sessions WHERE id = ?",
            )
            .bind(worked_subagent)
            .fetch_one(&agent.db)
            .await
            .unwrap();
            assert_eq!(expires, kept_until);

            assert_eq!(remove_expired(&agent.state).await.unwrap(), 1);
            assert_eq!(listed(&agent, expired).await, Value::Null);
            assert_eq!(listed(&agent, its_subagent).await, Value::Null);
            for kept in [
                recent,
                saved,
                lone_subagent,
                ran,
                queued,
                running,
                waiting,
                busy_parent,
                busy_subagent,
                worked_parent,
                worked_subagent,
            ] {
                assert_ne!(listed(&agent, kept).await, Value::Null, "{kept}");
            }

            // Without the queued message, the queued one goes too, with what it queued; a shorter
            // setting takes the recent one.
            sqlx::query("DELETE FROM queued_messages")
                .execute(&agent.db)
                .await
                .unwrap();
            let (code, _) = agent
                .call(
                    "PATCH",
                    "/settings",
                    Some(1),
                    Some(json!({ "temporary_session_days": 2 })),
                )
                .await;
            assert_eq!(code, StatusCode::OK);
            assert_eq!(remove_expired(&agent.state).await.unwrap(), 2);
            assert_eq!(listed(&agent, queued).await, Value::Null);
            assert_eq!(listed(&agent, recent).await, Value::Null);
            assert_ne!(listed(&agent, ran).await, Value::Null);
            let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM sessions WHERE id IN (?, ?)")
                .bind(expired)
                .bind(its_subagent)
                .fetch_one(&agent.db)
                .await
                .unwrap();
            assert_eq!(left, 0);
        }

        /// The days are a whole number from 1 to 90.
        #[tokio::test]
        async fn keeps_the_days_in_range() {
            let agent = Agent::new().await;
            for bad in [json!(0), json!(91), json!("3"), json!(2.5), json!(null)] {
                let body = json!({ "temporary_session_days": bad });
                let (code, _) = agent.call("PATCH", "/settings", Some(1), Some(body)).await;
                assert_eq!(code, StatusCode::BAD_REQUEST, "{bad}");
            }
            for good in [1, 90] {
                let body = json!({ "temporary_session_days": good });
                let (code, settings) = agent.call("PATCH", "/settings", Some(1), Some(body)).await;
                assert_eq!(code, StatusCode::OK);
                assert_eq!(settings["temporary_session_days"], good);
            }
            // The other settings stay.
            let (_, settings) = agent.call("GET", "/settings", Some(1), None).await;
            assert_eq!(settings["max_subagents"], 6);
            // A temporary session's expiry follows the setting.
            let made = create(&agent, json!({ "title": "t" })).await;
            let expires: String = sqlx::query_scalar(
                "SELECT strftime('%Y-%m-%dT%H:%M:%fZ', updated_at, '+90 days') FROM sessions
                 WHERE id = ?",
            )
            .bind(id(&made))
            .fetch_one(&agent.db)
            .await
            .unwrap();
            assert_eq!(made["expires_at"], json!(expires));
        }
    }
}
