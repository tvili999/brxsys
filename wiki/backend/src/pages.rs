//! The tree of pages, and reading and changing one. Everyone who can sign in sees and changes all
//! of them.

use std::collections::HashMap;

use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, SqliteConnection};

use crate::{
    AppState,
    error::{ApiError, Body, Path, line},
    patch::Patch,
    user::{Author, Reader},
    versions::{Change, Kind},
};

const MAX_TITLE: usize = 200;
const MAX_SUMMARY: usize = 300;
/// The longest page, in characters.
const MAX_CONTENT: usize = 1_000_000;

/// A page in the tree.
#[derive(Serialize, FromRow, Debug, Clone)]
pub struct TreePage {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub position: i64,
    pub title: String,
    pub version: i64,
    pub updated_at: String,
    /// How deep it's nested: 0 at the top.
    #[sqlx(default)]
    pub depth: u32,
}

#[derive(Serialize)]
struct Tree {
    pages: Vec<TreePage>,
}

#[derive(Serialize, FromRow, Debug, Clone)]
pub struct PageRef {
    pub id: i64,
    pub title: String,
}

#[derive(FromRow, Debug)]
struct PageRow {
    id: i64,
    parent_id: Option<i64>,
    position: i64,
    title: String,
    content: String,
    version: i64,
    created_by: String,
    created_at: String,
    updated_by: String,
    updated_at: String,
}

#[derive(Serialize, Debug)]
pub struct Page {
    pub id: i64,
    pub parent_id: Option<i64>,
    /// Its place among its siblings, from 0.
    pub position: i64,
    pub title: String,
    /// Markdown.
    pub content: String,
    /// What a save of this page names as its base.
    pub version: i64,
    pub created_by: String,
    pub created_at: String,
    pub updated_by: String,
    pub updated_at: String,
    /// The pages it's under, from the top.
    pub path: Vec<PageRef>,
    pub subpages: Vec<PageRef>,
}

/// A deleted page. The subpages that went with it aren't listed on their own.
#[derive(Serialize, FromRow)]
struct DeletedPage {
    id: i64,
    parent_id: Option<i64>,
    title: String,
    deleted_at: String,
    deleted_by: String,
    /// The package that deleted it for them, and its session, as in the versions.
    package: Option<String>,
    session_id: Option<i64>,
    /// How many pages under it come back with it.
    #[sqlx(default)]
    subpages: i64,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/tree", get(tree))
        .route("/pages", post(create))
        .route("/pages/{id}", get(read).patch(edit).delete(delete))
        .route("/pages/{id}/move", post(move_page))
        .route("/pages/{id}/revert", post(revert))
        .route("/pages/{id}/restore", post(restore))
        .route("/deleted", get(deleted))
}

/// Every page but the deleted ones, each followed by its subpages.
async fn tree(_: Reader, State(state): State<AppState>) -> Result<Json<Tree>, ApiError> {
    let rows: Vec<TreePage> = sqlx::query_as(
        "SELECT id, parent_id, position, title, version, updated_at FROM pages
         WHERE deleted_at IS NULL ORDER BY position DESC, id DESC",
    )
    .fetch_all(&state.db)
    .await?;
    let mut children: HashMap<Option<i64>, Vec<TreePage>> = HashMap::new();
    let mut pages = Vec::with_capacity(rows.len());
    for page in rows {
        children.entry(page.parent_id).or_default().push(page);
    }
    // From the top down, last sibling first on the stack. Pages under a deleted one are never
    // reached.
    let mut stack = children.remove(&None).unwrap_or_default();
    while let Some(page) = stack.pop() {
        for mut child in children.remove(&Some(page.id)).unwrap_or_default() {
            child.depth = page.depth + 1;
            stack.push(child);
        }
        pages.push(page);
    }
    Ok(Json(Tree { pages }))
}

async fn read(
    _: Reader,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Page>, ApiError> {
    // One transaction, so the page, its path and its subpages are from the same moment.
    let mut tx = state.db.begin().await?;
    Ok(Json(load(&mut tx, id).await?))
}

/// A page that isn't deleted, nor under a deleted one.
async fn load(conn: &mut SqliteConnection, id: i64) -> Result<Page, ApiError> {
    let path = path(conn, id).await?;
    let row: PageRow = sqlx::query_as("SELECT * FROM pages WHERE id = ?")
        .bind(id)
        .fetch_one(&mut *conn)
        .await?;
    let subpages = sqlx::query_as(
        "SELECT id, title FROM pages WHERE parent_id = ? AND deleted_at IS NULL
         ORDER BY position, id",
    )
    .bind(id)
    .fetch_all(conn)
    .await?;
    Ok(Page {
        id: row.id,
        parent_id: row.parent_id,
        position: row.position,
        title: row.title,
        content: row.content,
        version: row.version,
        created_by: row.created_by,
        created_at: row.created_at,
        updated_by: row.updated_by,
        updated_at: row.updated_at,
        path,
        subpages,
    })
}

/// The pages a page is under, from the top. An error if it doesn't exist, or was deleted.
pub async fn path(conn: &mut SqliteConnection, id: i64) -> Result<Vec<PageRef>, ApiError> {
    let chain: Vec<(i64, String, bool)> = sqlx::query_as(
        "WITH RECURSIVE up (id, parent_id, title, deleted, distance) AS (
             SELECT id, parent_id, title, deleted_at IS NOT NULL, 0 FROM pages WHERE id = ?
             UNION ALL
             SELECT p.id, p.parent_id, p.title, p.deleted_at IS NOT NULL, up.distance + 1
             FROM pages p JOIN up ON p.id = up.parent_id
         )
         SELECT id, title, deleted FROM up ORDER BY distance DESC",
    )
    .bind(id)
    .fetch_all(conn)
    .await?;
    if chain.is_empty() {
        return Err(ApiError::NotFound);
    }
    // The topmost deleted one: restoring that is the first step to getting this page back.
    if let Some((with, ..)) = chain.iter().find(|(.., deleted)| *deleted) {
        return Err(ApiError::Deleted {
            page: id,
            with: *with,
        });
    }
    Ok(chain[..chain.len() - 1]
        .iter()
        .map(|(id, title, _)| PageRef {
            id: *id,
            title: title.clone(),
        })
        .collect())
}

/// How many pages are under a page and shown with it.
async fn count_subpages(conn: &mut SqliteConnection, id: i64) -> Result<i64, ApiError> {
    Ok(sqlx::query_scalar(
        "WITH RECURSIVE down (id) AS (
             SELECT id FROM pages WHERE parent_id = ? AND deleted_at IS NULL
             UNION ALL
             SELECT p.id FROM pages p JOIN down ON p.parent_id = down.id
             WHERE p.deleted_at IS NULL
         )
         SELECT COUNT(*) FROM down",
    )
    .bind(id)
    .fetch_one(conn)
    .await?)
}

/// A new place for a page, checked: under `parent`, which must be there.
async fn check_parent(
    conn: &mut SqliteConnection,
    parent: Option<i64>,
) -> Result<Vec<PageRef>, ApiError> {
    let Some(parent) = parent else {
        return Ok(Vec::new());
    };
    path(conn, parent).await.map_err(|err| match err {
        ApiError::NotFound => ApiError::BadRequest(format!("there's no page {parent}")),
        ApiError::Deleted { .. } => {
            ApiError::BadRequest(format!("the parent, page {parent}, was deleted"))
        }
        err => err,
    })
}

/// Puts a page at `index` among `parent`'s subpages (the end by default), and numbers them. The
/// others only shift, which isn't a change of theirs.
async fn place(
    conn: &mut SqliteConnection,
    id: i64,
    parent: Option<i64>,
    index: Option<usize>,
) -> Result<(), ApiError> {
    let mut order = siblings(conn, parent, id).await?;
    let index = index.unwrap_or(order.len()).min(order.len());
    order.insert(index, id);
    sqlx::query("UPDATE pages SET parent_id = ? WHERE id = ?")
        .bind(parent)
        .bind(id)
        .execute(&mut *conn)
        .await?;
    number(conn, &order).await
}

/// The pages under `parent` in order, without the page `except`.
async fn siblings(
    conn: &mut SqliteConnection,
    parent: Option<i64>,
    except: i64,
) -> Result<Vec<i64>, ApiError> {
    Ok(sqlx::query_scalar(
        "SELECT id FROM pages WHERE parent_id IS ? AND deleted_at IS NULL AND id != ?
         ORDER BY position, id",
    )
    .bind(parent)
    .bind(except)
    .fetch_all(conn)
    .await?)
}

async fn number(conn: &mut SqliteConnection, order: &[i64]) -> Result<(), ApiError> {
    for (position, id) in order.iter().enumerate() {
        sqlx::query("UPDATE pages SET position = ?1 WHERE id = ?2 AND position != ?1")
            .bind(position as i64)
            .bind(id)
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

fn check_content(content: &str) -> Result<(), ApiError> {
    if content.chars().count() > MAX_CONTENT {
        return Err(ApiError::BadRequest(format!(
            "a page can be at most {MAX_CONTENT} characters"
        )));
    }
    if content.contains('\0') {
        return Err(ApiError::BadRequest(
            "a page can't have NUL characters".into(),
        ));
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewPage {
    title: String,
    #[serde(default)]
    content: String,
    /// At the top without one.
    parent_id: Option<i64>,
    /// The place among its siblings, from 0; the end without one.
    index: Option<usize>,
    /// What the page is for, for its history.
    summary: Option<String>,
}

/// What someone says about their own change; an empty one says nothing.
fn check_summary(summary: Option<String>) -> Result<Option<String>, ApiError> {
    summary
        .filter(|summary| !summary.trim().is_empty())
        .map(|summary| line("summary", &summary, MAX_SUMMARY))
        .transpose()
}

async fn create(
    author: Author,
    State(state): State<AppState>,
    Body(new): Body<NewPage>,
) -> Result<(StatusCode, Json<Page>), ApiError> {
    let title = line("title", &new.title, MAX_TITLE)?;
    check_content(&new.content)?;
    let summary = match check_summary(new.summary)? {
        Some(summary) => format!("Created the page: {summary}"),
        None => "Created the page".to_owned(),
    };
    let mut change = Change::begin(&state, author).await?;
    check_parent(change.conn(), new.parent_id).await?;
    let by = change.author().name.clone();
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO pages (parent_id, position, title, content, created_by, updated_by)
         VALUES (?, 0, ?, ?, ?, ?) RETURNING id",
    )
    .bind(new.parent_id)
    .bind(&title)
    .bind(&new.content)
    .bind(&by)
    .bind(&by)
    .fetch_one(change.conn())
    .await?;
    place(change.conn(), id, new.parent_id, new.index).await?;
    change
        .record(id, Kind::Create, &summary, None)
        .await?;
    let page = load(change.conn(), id).await?;
    change.commit(&state).await?;
    Ok((StatusCode::CREATED, Json(page)))
}

/// A save: a new title, and the content whole or as replacements in it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    /// The version it's based on.
    version: i64,
    title: Option<String>,
    content: Option<String>,
    /// Made one after the other, all of them or none.
    replacements: Option<Vec<Replacement>>,
    /// What it changes, for the page's history. Without one it only says that the text was edited.
    summary: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Replacement {
    /// Must be in the page exactly once.
    old_text: String,
    new_text: String,
}

async fn edit(
    author: Author,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Body(edit): Body<Edit>,
) -> Result<Json<Page>, ApiError> {
    if edit.content.is_some() && edit.replacements.is_some() {
        return Err(ApiError::BadRequest(
            "send either the whole content or replacements, not both".into(),
        ));
    }
    let replaces = edit.replacements.as_ref().is_some_and(|r| !r.is_empty());
    if edit.title.is_none() && edit.content.is_none() && !replaces {
        return Err(ApiError::BadRequest(
            "nothing to change: send title, content or replacements".into(),
        ));
    }
    let title = edit
        .title
        .map(|title| line("title", &title, MAX_TITLE))
        .transpose()?;
    if let Some(content) = &edit.content {
        check_content(content)?;
    }
    let summary = check_summary(edit.summary)?;

    let mut change = Change::begin(&state, author).await?;
    let page = load(change.conn(), id).await?;
    let stale = page.version != edit.version;
    let title = title.unwrap_or_else(|| page.title.clone());
    let content = match (edit.content, edit.replacements) {
        (Some(content), _) => content,
        // Not even tried on another text than they were written for.
        (None, Some(_)) if stale => return Err(ApiError::Stale(Box::new(page))),
        (None, Some(replacements)) => {
            let content = replace(&page.content, &replacements)?;
            check_content(&content)?;
            content
        }
        (None, None) => page.content.clone(),
    };
    // Already so, e.g. a save sent again because its answer got lost: no version, and nothing that
    // could be overwritten.
    if title == page.title && content == page.content {
        return Ok(Json(page));
    }
    if stale {
        return Err(ApiError::Stale(Box::new(page)));
    }
    sqlx::query("UPDATE pages SET title = ?, content = ? WHERE id = ?")
        .bind(&title)
        .bind(&content)
        .bind(id)
        .execute(change.conn())
        .await?;
    change.record_edit(id, summary.as_deref()).await?;
    let page = load(change.conn(), id).await?;
    change.commit(&state).await?;
    Ok(Json(page))
}

/// `content` with each replacement made in what the ones before it left.
fn replace(content: &str, replacements: &[Replacement]) -> Result<String, ApiError> {
    let mut content = content.to_owned();
    for (index, Replacement { old_text, new_text }) in replacements.iter().enumerate() {
        let refuse =
            |why: &str| ApiError::BadRequest(format!("replacement {}: old_text {why}", index + 1));
        let Some(first) = old_text.chars().next() else {
            return Err(refuse("is empty"));
        };
        let at = content
            .find(old_text.as_str())
            .ok_or_else(|| refuse("isn't in the page"))?;
        // From the next character on, so occurrences that overlap count as two.
        if content[at + first.len_utf8()..].contains(old_text.as_str()) {
            return Err(refuse(
                "is in the page more than once: include more of the text around it",
            ));
        }
        content.replace_range(at..at + old_text.len(), new_text);
    }
    Ok(content)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Move {
    /// `null` for the top; the parent it has when missing.
    #[serde(default)]
    parent_id: Patch<i64>,
    /// The place among its new siblings, from 0 and not counting the page itself. Without one it's
    /// the end of a new parent, and where the page is now under the same one.
    index: Option<usize>,
}

async fn move_page(
    author: Author,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Body(to): Body<Move>,
) -> Result<Json<Page>, ApiError> {
    let mut change = Change::begin(&state, author).await?;
    let page = load(change.conn(), id).await?;
    let parent = match to.parent_id {
        Patch::Missing => page.parent_id,
        Patch::Set(parent) => parent,
    };
    let above = check_parent(change.conn(), parent).await?;
    if parent == Some(id) || above.iter().any(|page| page.id == id) {
        return Err(ApiError::BadRequest(
            "a page can't be moved into itself or its own subpages".into(),
        ));
    }
    if to.index.is_none() && parent == page.parent_id {
        return Ok(Json(page));
    }
    place(change.conn(), id, parent, to.index).await?;
    let moved = load(change.conn(), id).await?;
    if moved.parent_id == page.parent_id && moved.position == page.position {
        return Ok(Json(page));
    }
    let summary = format!("Moved {}", from_to(&page, &moved));
    change
        .record(id, Kind::Move, &summary, Some(page.position))
        .await?;
    let page = load(change.conn(), id).await?;
    change.commit(&state).await?;
    Ok(Json(page))
}

/// What a move changed: the page it's under, or its place among the same siblings.
fn from_to(old: &Page, new: &Page) -> String {
    if old.parent_id == new.parent_id {
        return format!(
            "from place {} to {} among its siblings",
            old.position + 1,
            new.position + 1
        );
    }
    let name = |page: &Page| {
        page.path
            .last()
            .map_or_else(|| "the top".to_owned(), |page| format!("“{}”", page.title))
    };
    format!("from {} to {}", name(old), name(new))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Revert {
    /// The change to go back to before: its version.
    before: i64,
    /// The page's latest version, as whoever goes back knows it.
    version: i64,
}

#[derive(Serialize)]
struct Reverted {
    #[serde(flatten)]
    page: Page,
    /// Why the page didn't go back to its old place, if it couldn't.
    stays: Option<&'static str>,
}

/// Returns a page to how it was before one of its changes: its title, content and place. The later
/// changes are undone with it, and all of them stay in the versions, as this is a new one.
async fn revert(
    author: Author,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Body(revert): Body<Revert>,
) -> Result<Json<Reverted>, ApiError> {
    let mut change = Change::begin(&state, author).await?;
    let page = load(change.conn(), id).await?;
    // Another change since would be undone without anyone having seen it.
    if page.version != revert.version {
        return Err(ApiError::Stale(Box::new(page)));
    }
    let undone: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM versions WHERE page_id = ?1 AND number >= ?2
             AND EXISTS (SELECT 1 FROM versions WHERE page_id = ?1 AND number = ?2)",
    )
    .bind(id)
    .bind(revert.before)
    .fetch_one(change.conn())
    .await?;
    if undone == 0 {
        return Err(ApiError::BadRequest(format!(
            "the page has no version {}",
            revert.before
        )));
    }
    let old: Option<(String, String, Option<i64>)> = sqlx::query_as(
        "SELECT title, content, parent_id FROM versions WHERE page_id = ? AND number < ?
         ORDER BY number DESC LIMIT 1",
    )
    .bind(id)
    .bind(revert.before)
    .fetch_optional(change.conn())
    .await?;
    let Some((title, content, parent)) = old else {
        return Err(ApiError::BadRequest(
            "that's the page's first version: there's nothing before it".into(),
        ));
    };
    sqlx::query("UPDATE pages SET title = ?, content = ? WHERE id = ?")
        .bind(&title)
        .bind(&content)
        .bind(id)
        .execute(change.conn())
        .await?;

    // Its place before the first of the moves undone. Without any it stays where it is, also when
    // its siblings shifted it since.
    let place_before: Option<i64> = sqlx::query_scalar(
        "SELECT old_position FROM versions
         WHERE page_id = ? AND number >= ? AND old_position IS NOT NULL ORDER BY number LIMIT 1",
    )
    .bind(id)
    .bind(revert.before)
    .fetch_optional(change.conn())
    .await?;
    let mut stays = None;
    if let Some(position) = place_before {
        match check_parent(change.conn(), parent).await {
            Ok(above) if parent == Some(id) || above.iter().any(|page| page.id == id) => {
                stays = Some("the page it was under is one of its subpages now");
            }
            Ok(_) => {
                let index = usize::try_from(position).ok();
                place(change.conn(), id, parent, index).await?;
            }
            Err(ApiError::BadRequest(_)) => stays = Some("the page it was under is deleted"),
            Err(err) => return Err(err),
        }
    }

    let after = load(change.conn(), id).await?;
    let moved = after.parent_id != page.parent_id || after.position != page.position;
    // Already so, e.g. after a change that was changed back.
    if !moved && title == page.title && content == page.content {
        return Ok(Json(Reverted { page, stays }));
    }
    let mut summary = match undone {
        1 => "Went back to before the last change".to_owned(),
        n => format!("Went back to before the last {n} changes"),
    };
    if title != page.title {
        summary += &format!(", renamed from “{}” to “{title}”", page.title);
    }
    if moved {
        summary += &format!(", moved {}", from_to(&page, &after));
    }
    if let Some(why) = stays {
        summary += &format!(". It stays where it is, as {why}");
    }
    change
        .record(id, Kind::Revert, &summary, moved.then_some(page.position))
        .await?;
    let page = load(change.conn(), id).await?;
    change.commit(&state).await?;
    Ok(Json(Reverted { page, stays }))
}

/// Hides a page with its subpages. Everything is kept, and [`restore`] brings it back.
async fn delete(
    author: Author,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let mut change = Change::begin(&state, author).await?;
    let page = load(change.conn(), id).await?;
    let subpages = count_subpages(change.conn(), id).await?;
    sqlx::query("UPDATE pages SET deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE id = ?")
        .bind(id)
        .execute(change.conn())
        .await?;
    let left = siblings(change.conn(), page.parent_id, id).await?;
    number(change.conn(), &left).await?;
    let summary = match subpages {
        0 => "Deleted the page".to_owned(),
        1 => "Deleted the page with its subpage".to_owned(),
        n => format!("Deleted the page with its {n} subpages"),
    };
    change.record(id, Kind::Delete, &summary, None).await?;
    change.commit(&state).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Brings a deleted page back with the subpages that went with it: in its old place, or last at
/// the top when the page it was under is deleted.
async fn restore(
    author: Author,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Page>, ApiError> {
    let mut change = Change::begin(&state, author).await?;
    let (deleted, parent, position): (bool, Option<i64>, i64) = sqlx::query_as(
        "SELECT deleted_at IS NOT NULL, parent_id, position FROM pages WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(change.conn())
    .await?
    .ok_or(ApiError::NotFound)?;
    if !deleted {
        return Err(ApiError::Conflict(match path(change.conn(), id).await {
            Err(ApiError::Deleted { with, .. }) => {
                format!("the page was deleted with page {with}: restore that one")
            }
            Err(err) => return Err(err),
            Ok(_) => "the page isn't deleted".into(),
        }));
    }
    let parent_there = match parent {
        None => true,
        Some(parent) => match path(change.conn(), parent).await {
            Ok(_) => true,
            Err(ApiError::Deleted { .. }) => false,
            Err(err) => return Err(err),
        },
    };
    sqlx::query("UPDATE pages SET deleted_at = NULL WHERE id = ?")
        .bind(id)
        .execute(change.conn())
        .await?;
    let (summary, old_position) = if parent_there {
        let index = usize::try_from(position).ok();
        place(change.conn(), id, parent, index).await?;
        ("Restored the page", None)
    } else {
        place(change.conn(), id, None, None).await?;
        (
            "Restored the page to the top, as the page it was under is deleted",
            Some(position),
        )
    };
    change
        .record(id, Kind::Restore, summary, old_position)
        .await?;
    let page = load(change.conn(), id).await?;
    change.commit(&state).await?;
    Ok(Json(page))
}

/// The deleted pages, the last deleted first.
async fn deleted(
    _: Reader,
    State(state): State<AppState>,
) -> Result<Json<Vec<DeletedPage>>, ApiError> {
    let mut tx = state.db.begin().await?;
    let mut pages: Vec<DeletedPage> = sqlx::query_as(
        "SELECT p.id, p.parent_id, p.title, p.deleted_at, v.username AS deleted_by, v.package,
             v.session_id
         FROM pages p JOIN versions v ON v.page_id = p.id AND v.number = p.version
         WHERE p.deleted_at IS NOT NULL ORDER BY p.deleted_at DESC, p.id DESC",
    )
    .fetch_all(&mut *tx)
    .await?;
    for page in &mut pages {
        page.subpages = count_subpages(&mut tx, page.id).await?;
    }
    Ok(Json(pages))
}
