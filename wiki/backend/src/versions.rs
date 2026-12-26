//! Every change of a page is a version: who, when, a short summary, and the page after it.
//!
//! A [`Change`] is one transaction by one user. Each page it changes gets a version in it, and the
//! live updates go out only once it's committed.

use axum::{Json, Router, extract::State, routing::get};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, Sqlite, SqliteConnection, Transaction};

use crate::{
    AppState,
    error::{ApiError, Path, Query},
    events::{COMMENT, Event},
    user::{Author, Reader},
};

/// Autosaves of one person less than this apart, with no other change between, are one version: an
/// SQLite date modifier.
const SITTING: &str = "-10 minutes";

/// What a version did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Create,
    Edit,
    Rename,
    Move,
    Delete,
    Restore,
    /// Went back to before an earlier change.
    Revert,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Edit => "edit",
            Self::Rename => "rename",
            Self::Move => "move",
            Self::Delete => "delete",
            Self::Restore => "restore",
            Self::Revert => "revert",
        }
    }
}

/// A version in a page's list; its content is only in the version itself.
#[derive(Serialize, FromRow, Debug)]
pub struct VersionSummary {
    #[sqlx(rename = "number")]
    pub version: i64,
    pub kind: String,
    pub summary: String,
    pub title: String,
    pub parent_id: Option<i64>,
    pub position: i64,
    pub user_id: i64,
    pub username: String,
    /// The package that acted for the user, and its session (e.g. `agent` and the session's id).
    pub package: Option<String>,
    pub session_id: Option<i64>,
    pub created_at: String,
    /// The last autosave that's in it.
    pub updated_at: String,
}

#[derive(Serialize, FromRow, Debug)]
pub struct Version {
    #[serde(flatten)]
    #[sqlx(flatten)]
    pub summary: VersionSummary,
    pub content: String,
    /// The version before it, which it's a change of; none for the page's first.
    pub previous: Option<i64>,
    /// How many changes came after it.
    pub later: i64,
    /// The page's latest version.
    pub latest: i64,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/pages/{id}/versions", get(list))
        .route("/pages/{id}/versions/{version}", get(one))
}

#[derive(Deserialize)]
struct ListQuery {
    /// Only versions before this one, for the next part of a long list.
    before: Option<i64>,
    limit: Option<i64>,
}

/// A page's versions, newest first; a deleted page's too.
async fn list(
    _: Reader,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<VersionSummary>>, ApiError> {
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pages WHERE id = ?)")
        .bind(id)
        .fetch_one(&state.db)
        .await?;
    if !exists {
        return Err(ApiError::NotFound);
    }
    let versions = sqlx::query_as(
        "SELECT * FROM versions WHERE page_id = ?1 AND (?2 IS NULL OR number < ?2)
         ORDER BY number DESC LIMIT ?3",
    )
    .bind(id)
    .bind(query.before)
    .bind(query.limit.unwrap_or(50).clamp(1, 500))
    .fetch_all(&state.db)
    .await?;
    Ok(Json(versions))
}

async fn one(
    _: Reader,
    State(state): State<AppState>,
    Path((id, version)): Path<(i64, i64)>,
) -> Result<Json<Version>, ApiError> {
    // One statement, so all of it is from the same moment.
    sqlx::query_as(
        "SELECT v.*,
             (SELECT MAX(number) FROM versions WHERE page_id = v.page_id AND number < v.number)
                 AS previous,
             (SELECT COUNT(*) FROM versions WHERE page_id = v.page_id AND number > v.number)
                 AS later,
             (SELECT MAX(number) FROM versions WHERE page_id = v.page_id) AS latest
         FROM versions v WHERE v.page_id = ? AND v.number = ?",
    )
    .bind(id)
    .bind(version)
    .fetch_optional(&state.db)
    .await?
    .map(Json)
    .ok_or(ApiError::NotFound)
}

/// A change by a user: a transaction, and the live updates it sends once it's committed.
pub struct Change {
    tx: Transaction<'static, Sqlite>,
    author: Author,
    events: Vec<Event>,
}

impl Change {
    /// Takes the write lock at once: a transaction that reads first and writes later is refused
    /// ("database is locked") when another one wrote in between.
    pub async fn begin(state: &AppState, author: Author) -> Result<Self, ApiError> {
        Ok(Self {
            tx: state.db.begin_with("BEGIN IMMEDIATE").await?,
            author,
            events: Vec::new(),
        })
    }

    pub fn conn(&mut self) -> &mut SqliteConnection {
        &mut self.tx
    }

    pub fn author(&self) -> &Author {
        &self.author
    }

    /// Records a page's new version, from its row as the change left it. A change that moved the
    /// page gives the place it had among its siblings.
    pub async fn record(
        &mut self,
        page_id: i64,
        kind: Kind,
        summary: &str,
        old_position: Option<i64>,
    ) -> Result<(), ApiError> {
        let number = self.next_number(page_id).await?;
        sqlx::query(
            "INSERT INTO versions (page_id, number, kind, summary, title, content, parent_id,
                                   position, old_position, user_id, username, package, session_id)
             SELECT id, version, ?, ?, title, content, parent_id, position, ?, ?, ?, ?, ?
             FROM pages WHERE id = ?",
        )
        .bind(kind.as_str())
        .bind(summary)
        .bind(old_position)
        .bind(self.author.id)
        .bind(&self.author.name)
        .bind(&self.author.package)
        .bind(self.author.session)
        .bind(page_id)
        .execute(&mut *self.tx)
        .await?;
        self.changed(page_id, kind, number);
        Ok(())
    }

    /// Records a change of a page's title or content: as a version of its own, or as part of the
    /// latest one when that's the same person's edit in the same sitting. What a package did for
    /// a user (a session's change) always stays apart, and so does a change with a `summary` of its
    /// own from the changes before it.
    pub async fn record_edit(
        &mut self,
        page_id: i64,
        summary: Option<&str>,
    ) -> Result<(), ApiError> {
        let own_page = self.author.package.is_none() && summary.is_none();
        let latest: Option<i64> = sqlx::query_scalar(
            "SELECT v.id FROM versions v JOIN pages p ON p.id = v.page_id AND p.version = v.number
             WHERE p.id = ?1 AND ?2 AND v.kind IN ('edit', 'rename') AND v.user_id = ?3
                 AND v.package IS NULL AND v.updated_at > strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?4)",
        )
        .bind(page_id)
        .bind(own_page)
        .bind(self.author.id)
        .bind(SITTING)
        .fetch_optional(&mut *self.tx)
        .await?;

        // What's described is the whole version: from the page before it to the page now.
        let (old_title, old_content): (String, String) = sqlx::query_as(
            "SELECT title, content FROM versions WHERE page_id = ? AND id IS NOT ?
             ORDER BY number DESC LIMIT 1",
        )
        .bind(page_id)
        .bind(latest)
        .fetch_one(&mut *self.tx)
        .await?;
        let (title, content): (String, String) =
            sqlx::query_as("SELECT title, content FROM pages WHERE id = ?")
                .bind(page_id)
                .fetch_one(&mut *self.tx)
                .await?;
        let (kind, mut described) = match (title != old_title, content != old_content) {
            (true, false) => (
                Kind::Rename,
                format!("Renamed from “{old_title}” to “{title}”"),
            ),
            (true, true) => (
                Kind::Edit,
                format!("Renamed from “{old_title}” to “{title}”, and edited the text"),
            ),
            (false, true) => (Kind::Edit, "Edited the text".to_owned()),
            // Only in a merged one.
            (false, false) => (Kind::Edit, "Edited, and changed it back".to_owned()),
        };

        if let Some(summary) = summary {
            // A new name is told in any case: a summary may leave it out.
            described = match title != old_title {
                true => format!("Renamed from “{old_title}” to “{title}”: {summary}"),
                false => summary.to_owned(),
            };
        }

        let Some(latest) = latest else {
            return self.record(page_id, kind, &described, None).await;
        };
        let number = self.next_number(page_id).await?;
        sqlx::query(
            "UPDATE versions SET number = ?, kind = ?, summary = ?, title = ?, content = ?,
                 username = ?, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE id = ?",
        )
        .bind(number)
        .bind(kind.as_str())
        .bind(&described)
        .bind(&title)
        .bind(&content)
        .bind(&self.author.name)
        .bind(latest)
        .execute(&mut *self.tx)
        .await?;
        self.changed(page_id, kind, number);
        Ok(())
    }

    /// Counts the page's version up, and stamps the page with who changed it.
    async fn next_number(&mut self, page_id: i64) -> Result<i64, ApiError> {
        Ok(sqlx::query_scalar(
            "UPDATE pages SET version = version + 1, updated_by = ?,
                 updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE id = ? RETURNING version",
        )
        .bind(&self.author.name)
        .bind(page_id)
        .fetch_one(&mut *self.tx)
        .await?)
    }

    fn changed(&mut self, page_id: i64, kind: Kind, version: i64) {
        self.events.push(Event {
            page_id,
            kind: kind.as_str(),
            version,
            by: self.author.name.clone(),
        });
    }

    /// Tells who watches of a change of a page's comments, which leaves no version.
    pub async fn commented(&mut self, page_id: i64) -> Result<(), ApiError> {
        let version = sqlx::query_scalar("SELECT version FROM pages WHERE id = ?")
            .bind(page_id)
            .fetch_one(&mut *self.tx)
            .await?;
        self.events.push(Event {
            page_id,
            kind: COMMENT,
            version,
            by: self.author.name.clone(),
        });
        Ok(())
    }

    pub async fn commit(self, state: &AppState) -> Result<(), ApiError> {
        self.tx.commit().await?;
        for event in self.events {
            state.events.publish(event);
        }
        Ok(())
    }
}
