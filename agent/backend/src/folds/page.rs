//! The folded parts of a session on its page, where the user can unfold them.

use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, post},
};
use serde::{Serialize, Serializer};
use serde_json::Value;
use sqlx::FromRow;

use super::Fold;
use crate::{
    AppState,
    error::ApiError,
    sessions::{self, ContextSize},
    user::User,
};

#[derive(Serialize)]
struct Folded {
    #[serde(flatten)]
    fold: Fold,
    /// Whether it can be unfolded: not once the session was compacted after it, as the model gets
    /// neither the note nor the messages then.
    can_unfold: bool,
}

/// A call to the session's model about folding, kept by `runs/fold.rs`.
#[derive(Serialize, FromRow)]
struct Call {
    /// `start`, `note` or `decide`.
    purpose: String,
    answer: String,
    /// The tokens it took, when its provider said, and what answered it: as on a reply.
    #[serde(serialize_with = "as_json")]
    usage: Option<String>,
    #[serde(serialize_with = "as_json")]
    served_by: Option<String>,
    ms: i64,
    created_at: String,
}

/// What's kept as JSON, as what it holds.
fn as_json<S: Serializer>(kept: &Option<String>, serializer: S) -> Result<S::Ok, S::Error> {
    let held: Option<Value> = kept.as_ref().and_then(|kept| serde_json::from_str(kept).ok());
    held.serialize(serializer)
}

#[derive(Serialize)]
struct Folds {
    folds: Vec<Folded>,
    calls: Vec<Call>,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/sessions/{id}/folds", get(list))
        .route("/sessions/{id}/folds/{number}/unfold", post(unfold))
}

/// The session's folded parts and the calls that folding took, oldest first.
async fn list(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Folds>, ApiError> {
    sessions::ensure_owned(&state.db, user, id).await?;
    let compacted = sessions::last_compaction(&state.db, id).await?;
    let compacted = compacted.map_or(0, |summary| summary.id);
    let folds: Vec<Fold> = sqlx::query_as(
        "SELECT number, first_message, last_message, note, uis, tokens_before, tokens_after
         FROM folds WHERE session_id = ? AND unfolded_at IS NULL ORDER BY number",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await?;
    let folds = folds.into_iter().map(|fold| {
        let can_unfold = fold.last_message > compacted;
        Folded { fold, can_unfold }
    });
    let calls = sqlx::query_as(
        "SELECT purpose, answer, usage, served_by, ms, created_at FROM fold_calls
         WHERE session_id = ? ORDER BY id",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(Folds { folds: folds.collect(), calls }))
}

/// Gives the model the whole part again, from its next message on. It isn't folded again, as only
/// work after the starting point is. The answer is how full the context is about to be.
async fn unfold(
    user: User,
    State(state): State<AppState>,
    Path((id, number)): Path<(i64, i64)>,
) -> Result<Json<ContextSize>, ApiError> {
    sessions::ensure_owned(&state.db, user, id).await?;
    let compacted = sessions::last_compaction(&state.db, id).await?;
    let mut tx = state.db.begin().await?;
    // Written first, so a run can't start in between unseen (see `sessions::start_turn`).
    let unfolded: Option<(i64, i64)> = sqlx::query_as(
        "UPDATE folds SET unfolded_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE session_id = ? AND number = ? AND unfolded_at IS NULL
         RETURNING last_message, tokens_before - tokens_after",
    )
    .bind(id)
    .bind(number)
    .fetch_optional(&mut *tx)
    .await?;
    let (last, more) = unfolded.ok_or(ApiError::NotFound)?;
    if state.runs.is_running(id) {
        return Err(sessions::already_running());
    }
    if compacted.is_some_and(|summary| summary.id > last) {
        return Err(ApiError::Conflict("the session was compacted since".into()));
    }
    let size = sessions::grow_context(&mut *tx, id, more).await?;
    tx.commit().await?;
    Ok(Json(size))
}
