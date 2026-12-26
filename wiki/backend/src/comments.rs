//! Comments on passages of a page, in threads. They're beside the page: they never change its
//! Markdown, its versions or what's searched.
//!
//! A thread keeps the text it's about with some of the text around it. Finding that in the page as
//! it is now is the frontend's part (`comments/anchor.ts`), which has the page as it reads. It tells
//! where it found the threads after a change ([`follow`]).

use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, patch, post, put},
};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, SqliteConnection};

use crate::{
    AppState,
    error::{ApiError, Body, Path, Query},
    pages,
    user::{Author, Reader},
    versions::Change,
};

/// The longest comment, text commented on, and text kept from each side of it, in characters.
const MAX_BODY: usize = 10_000;
const MAX_QUOTE: usize = 20_000;
const MAX_AROUND: usize = 200;

#[derive(Serialize, FromRow, Debug)]
struct Thread {
    id: i64,
    page_id: i64,
    /// The text it's about, as last seen in the page.
    quote: String,
    prefix: String,
    suffix: String,
    /// How far into the page's text it was.
    position: i64,
    /// The text as it was when the thread was started.
    original_quote: String,
    original_prefix: String,
    original_suffix: String,
    created_at: String,
    /// All null while it's open.
    resolved_at: Option<String>,
    resolved_by: Option<String>,
    resolved_package: Option<String>,
    resolved_session: Option<i64>,
    /// The oldest first.
    #[sqlx(skip)]
    comments: Vec<Comment>,
}

#[derive(Serialize, FromRow, Debug)]
struct Comment {
    id: i64,
    #[serde(skip)]
    thread_id: i64,
    /// Plain text.
    body: String,
    user_id: i64,
    username: String,
    /// The package that acted for the user, and its session (e.g. `agent` and the session's id).
    package: Option<String>,
    session_id: Option<i64>,
    created_at: String,
    edited_at: Option<String>,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/pages/{id}/threads", get(list).post(start))
        .route("/pages/{id}/anchors", put(follow))
        .route("/threads/{id}/comments", post(reply))
        .route("/threads/{id}/resolve", post(resolve))
        .route("/threads/{id}/reopen", post(reopen))
        .route("/comments/{id}", patch(edit).delete(delete))
}

#[derive(Deserialize)]
struct ListQuery {
    /// Only the resolved ones, or only the open ones; all without it.
    resolved: Option<bool>,
}

/// A page's threads, the oldest first.
async fn list(
    _: Reader,
    State(state): State<AppState>,
    Path(page): Path<i64>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<Thread>>, ApiError> {
    let mut tx = state.db.begin().await?;
    pages::path(&mut tx, page).await?;
    let mut threads: Vec<Thread> = sqlx::query_as(
        "SELECT * FROM threads
         WHERE page_id = ?1 AND (?2 IS NULL OR (resolved_at IS NOT NULL) = ?2) ORDER BY id",
    )
    .bind(page)
    .bind(query.resolved)
    .fetch_all(&mut *tx)
    .await?;
    let comments: Vec<Comment> = sqlx::query_as(
        "SELECT c.* FROM comments c JOIN threads t ON t.id = c.thread_id WHERE t.page_id = ?
         ORDER BY c.id",
    )
    .bind(page)
    .fetch_all(&mut *tx)
    .await?;
    for comment in comments {
        if let Ok(at) = threads.binary_search_by_key(&comment.thread_id, |thread| thread.id) {
            threads[at].comments.push(comment);
        }
    }
    Ok(Json(threads))
}

/// A thread of a page that's there.
async fn load(conn: &mut SqliteConnection, id: i64) -> Result<Thread, ApiError> {
    let mut thread: Thread = sqlx::query_as("SELECT * FROM threads WHERE id = ?")
        .bind(id)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or(ApiError::NotFound)?;
    pages::path(conn, thread.page_id).await?;
    thread.comments = sqlx::query_as("SELECT * FROM comments WHERE thread_id = ? ORDER BY id")
        .bind(id)
        .fetch_all(conn)
        .await?;
    Ok(thread)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    body: String,
}

fn check_body(body: &str) -> Result<&str, ApiError> {
    let body = body.trim();
    if body.is_empty() {
        return Err(ApiError::BadRequest("the comment is empty".into()));
    }
    check_text("comment", body, MAX_BODY)?;
    Ok(body)
}

fn check_text(what: &str, text: &str, max: usize) -> Result<(), ApiError> {
    if text.chars().count() > max {
        return Err(ApiError::BadRequest(format!(
            "the {what} can be at most {max} characters"
        )));
    }
    if text.contains('\0') {
        return Err(ApiError::BadRequest(format!(
            "the {what} can't have NUL characters"
        )));
    }
    Ok(())
}

/// The text a thread is about, and what's around it.
fn check_anchor(quote: &str, prefix: &str, suffix: &str) -> Result<(), ApiError> {
    if quote.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "the quote is empty: it's the text the comment is about".into(),
        ));
    }
    check_text("quote", quote, MAX_QUOTE)?;
    check_text("prefix", prefix, MAX_AROUND)?;
    check_text("suffix", suffix, MAX_AROUND)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewThread {
    quote: String,
    #[serde(default)]
    prefix: String,
    #[serde(default)]
    suffix: String,
    #[serde(default)]
    position: u32,
    body: String,
}

async fn start(
    author: Author,
    State(state): State<AppState>,
    Path(page): Path<i64>,
    Body(new): Body<NewThread>,
) -> Result<(StatusCode, Json<Thread>), ApiError> {
    let body = check_body(&new.body)?;
    check_anchor(&new.quote, &new.prefix, &new.suffix)?;
    let mut change = Change::begin(&state, author).await?;
    pages::path(change.conn(), page).await?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO threads (page_id, quote, prefix, suffix, position,
                              original_quote, original_prefix, original_suffix)
         VALUES (?1, ?2, ?3, ?4, ?5, ?2, ?3, ?4) RETURNING id",
    )
    .bind(page)
    .bind(&new.quote)
    .bind(&new.prefix)
    .bind(&new.suffix)
    .bind(new.position)
    .fetch_one(change.conn())
    .await?;
    add(&mut change, id, body).await?;
    Ok((StatusCode::CREATED, finish(change, &state, id).await?))
}

async fn add(change: &mut Change, thread: i64, body: &str) -> Result<(), ApiError> {
    let author = change.author().clone();
    sqlx::query(
        "INSERT INTO comments (thread_id, body, user_id, username, package, session_id)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(thread)
    .bind(body)
    .bind(author.id)
    .bind(author.name)
    .bind(author.package)
    .bind(author.session)
    .execute(change.conn())
    .await?;
    Ok(())
}

/// The thread after a change of it, once that's committed.
async fn finish(mut change: Change, state: &AppState, id: i64) -> Result<Json<Thread>, ApiError> {
    let thread = load(change.conn(), id).await?;
    change.commented(thread.page_id).await?;
    change.commit(state).await?;
    Ok(Json(thread))
}

async fn reply(
    author: Author,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Body(new): Body<Written>,
) -> Result<(StatusCode, Json<Thread>), ApiError> {
    let body = check_body(&new.body)?;
    let mut change = Change::begin(&state, author).await?;
    // It would be hidden with the thread.
    if load(change.conn(), id).await?.resolved_at.is_some() {
        return Err(ApiError::Conflict(
            "the thread is resolved: reopen it to reply".into(),
        ));
    }
    add(&mut change, id, body).await?;
    Ok((StatusCode::CREATED, finish(change, &state, id).await?))
}

/// Resolving a thread that is resolved leaves it as it is, and who did it.
async fn resolve(
    author: Author,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Thread>, ApiError> {
    let mut change = Change::begin(&state, author).await?;
    let thread = load(change.conn(), id).await?;
    if thread.resolved_at.is_some() {
        return Ok(Json(thread));
    }
    let author = change.author().clone();
    sqlx::query(
        "UPDATE threads SET resolved_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), resolved_by = ?,
             resolved_package = ?, resolved_session = ? WHERE id = ?",
    )
    .bind(author.name)
    .bind(author.package)
    .bind(author.session)
    .bind(id)
    .execute(change.conn())
    .await?;
    finish(change, &state, id).await
}

async fn reopen(
    author: Author,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Thread>, ApiError> {
    let mut change = Change::begin(&state, author).await?;
    let thread = load(change.conn(), id).await?;
    if thread.resolved_at.is_none() {
        return Ok(Json(thread));
    }
    sqlx::query(
        "UPDATE threads SET resolved_at = NULL, resolved_by = NULL, resolved_package = NULL,
             resolved_session = NULL WHERE id = ?",
    )
    .bind(id)
    .execute(change.conn())
    .await?;
    finish(change, &state, id).await
}

/// A comment with its thread, whose page must be there.
async fn load_comment(
    conn: &mut SqliteConnection,
    id: i64,
) -> Result<(Comment, Thread), ApiError> {
    let comment: Comment = sqlx::query_as("SELECT * FROM comments WHERE id = ?")
        .bind(id)
        .fetch_optional(&mut *conn)
        .await?
        .ok_or(ApiError::NotFound)?;
    let thread = load(conn, comment.thread_id).await?;
    Ok((comment, thread))
}

/// Only what one wrote oneself: a package can't change what its user wrote, nor the user what a
/// package wrote for them.
async fn edit(
    author: Author,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Body(new): Body<Written>,
) -> Result<Json<Thread>, ApiError> {
    let body = check_body(&new.body)?;
    let mut change = Change::begin(&state, author).await?;
    let (comment, thread) = load_comment(change.conn(), id).await?;
    let author = change.author();
    if comment.user_id != author.id || comment.package != author.package {
        return Err(ApiError::Forbidden(
            "only who wrote a comment can edit it".into(),
        ));
    }
    if comment.body == body {
        return Ok(Json(thread));
    }
    sqlx::query(
        "UPDATE comments SET body = ?, edited_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE id = ?",
    )
    .bind(body)
    .bind(id)
    .execute(change.conn())
    .await?;
    finish(change, &state, thread.id).await
}

/// One's own, and what a package wrote for oneself. The thread goes with its last comment.
async fn delete(
    author: Author,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let mut change = Change::begin(&state, author).await?;
    let (comment, thread) = load_comment(change.conn(), id).await?;
    let author = change.author();
    if comment.user_id != author.id
        || (author.package.is_some() && comment.package != author.package)
    {
        return Err(ApiError::Forbidden(
            "only who wrote a comment can delete it".into(),
        ));
    }
    let query = match thread.comments.len() {
        1 => sqlx::query("DELETE FROM threads WHERE id = ?").bind(thread.id),
        _ => sqlx::query("DELETE FROM comments WHERE id = ?").bind(id),
    };
    query.execute(change.conn()).await?;
    change.commented(thread.page_id).await?;
    change.commit(&state).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Anchors {
    /// The page's version the texts were found in.
    version: i64,
    anchors: Vec<Anchor>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Anchor {
    thread_id: i64,
    quote: String,
    prefix: String,
    suffix: String,
    position: u32,
}

/// Where threads' texts are after a change of the page. Refused when the page changed again since.
/// Nobody's told: every open page follows the texts by itself.
async fn follow(
    author: Author,
    State(state): State<AppState>,
    Path(page): Path<i64>,
    Body(new): Body<Anchors>,
) -> Result<StatusCode, ApiError> {
    for anchor in &new.anchors {
        check_anchor(&anchor.quote, &anchor.prefix, &anchor.suffix)?;
    }
    let mut change = Change::begin(&state, author).await?;
    pages::path(change.conn(), page).await?;
    let version: i64 = sqlx::query_scalar("SELECT version FROM pages WHERE id = ?")
        .bind(page)
        .fetch_one(change.conn())
        .await?;
    if version != new.version {
        return Err(ApiError::Conflict(format!(
            "the page changed since: it's at version {version} now"
        )));
    }
    for anchor in &new.anchors {
        // One that was deleted meanwhile, or is of another page, isn't there to change.
        sqlx::query(
            "UPDATE threads SET quote = ?, prefix = ?, suffix = ?, position = ?
             WHERE id = ? AND page_id = ?",
        )
        .bind(&anchor.quote)
        .bind(&anchor.prefix)
        .bind(&anchor.suffix)
        .bind(anchor.position)
        .bind(anchor.thread_id)
        .bind(page)
        .execute(change.conn())
        .await?;
    }
    change.commit(&state).await?;
    Ok(StatusCode::NO_CONTENT)
}
