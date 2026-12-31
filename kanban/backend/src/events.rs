//! What happened, for the activity feed, the live updates, and (later) automations.
//!
//! Every change goes through a [`Change`]: its writes and its events are one transaction, and the
//! events are broadcast only once it's committed, so watchers never see a change that didn't
//! happen.
//!
//! Changes are made one at a time, in the order they came. Nothing slow, such as a call to another
//! package, belongs inside one: it would hold up all the others.

use std::{convert::Infallible, sync::Arc, time::Duration};

use axum::{
    Json, Router,
    extract::{Query, State},
    response::sse::{self, KeepAlive, Sse},
    routing::get,
};
use futures_util::{Stream, stream};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{FromRow, Sqlite, SqliteConnection, Transaction};
use tokio::sync::{
    Mutex, OwnedMutexGuard,
    broadcast::{self, error::RecvError},
};

use crate::{
    AppState,
    error::ApiError,
    user::{User, Via},
};

#[derive(Serialize, Debug, Clone)]
pub struct Event {
    pub id: i64,
    pub board_id: Option<i64>,
    pub task_id: Option<i64>,
    pub kind: String,
    pub summary: String,
    pub data: Value,
    pub actor: String,
    /// The system's id of the user, when known.
    #[serde(skip)]
    pub actor_id: Option<i64>,
    pub at: String,
}

#[derive(FromRow)]
struct EventRow {
    id: i64,
    board_id: Option<i64>,
    task_id: Option<i64>,
    kind: String,
    summary: String,
    data: String,
    actor: String,
    actor_id: Option<i64>,
    at: String,
}

impl From<EventRow> for Event {
    fn from(row: EventRow) -> Self {
        Self {
            id: row.id,
            board_id: row.board_id,
            task_id: row.task_id,
            kind: row.kind,
            summary: row.summary,
            data: serde_json::from_str(&row.data).unwrap_or(Value::Null),
            actor: row.actor,
            actor_id: row.actor_id,
            at: row.at,
        }
    }
}

/// The channel events go out on once committed, and the turn changes wait for.
#[derive(Clone)]
pub struct Events {
    sender: broadcast::Sender<Event>,
    turn: Arc<Mutex<()>>,
}

impl Events {
    pub fn new() -> Self {
        Self {
            sender: broadcast::channel(512).0,
            turn: Arc::default(),
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.sender.subscribe()
    }

    fn publish(&self, events: Vec<Event>) {
        for event in events {
            tracing::debug!(id = event.id, kind = event.kind, "event");
            // No receivers is fine: nobody's watching.
            let _ = self.sender.send(event);
        }
    }
}

/// An event to record: what it's about, and what happened.
pub struct NewEvent<'a> {
    pub board_id: Option<i64>,
    pub task_id: Option<i64>,
    pub kind: &'a str,
    pub summary: String,
    pub data: Value,
}

/// A change by a user (or a package): a transaction, and the events it records. A change a
/// package's session made (the agent's, for its user) names that session in each event: in its
/// summary, and as `session` and `via` in its data.
pub struct Change {
    tx: Transaction<'static, Sqlite>,
    events: Vec<Event>,
    pub actor: String,
    actor_id: Option<i64>,
    via: Option<Via>,
    /// Held until the change is committed or dropped.
    _turn: OwnedMutexGuard<()>,
}

impl Change {
    /// Waits for the changes before it, then starts one.
    pub async fn begin(state: &AppState, user: &User) -> Result<Self, ApiError> {
        // Waiting here and not in SQLite keeps the pool's connections free for reads.
        let turn = state.events.turn.clone().lock_owned().await;
        Ok(Self {
            // Takes the write lock before anything is read. A transaction that has read already
            // doesn't get to wait for it: SQLite fails its first write at once when another
            // connection is writing, or has written since (e.g. the automations, which also write
            // outside of changes).
            tx: state.db.begin_with("BEGIN IMMEDIATE").await?,
            events: Vec::new(),
            actor: user.name.clone(),
            actor_id: user.id,
            via: user.via.clone(),
            _turn: turn,
        })
    }

    /// The user making the change; `None` for a package acting as itself.
    pub fn actor_id(&self) -> Option<i64> {
        self.actor_id
    }

    pub fn conn(&mut self) -> &mut SqliteConnection {
        &mut self.tx
    }

    pub async fn record(&mut self, mut event: NewEvent<'_>) -> Result<(), ApiError> {
        if let Some(via) = &self.via {
            event.summary += &format!(" (via {} session {})", via.package, via.session);
            if let Some(data) = event.data.as_object_mut() {
                data.insert("session".into(), via.session.into());
                data.insert("via".into(), via.package.clone().into());
            }
        }
        let row: EventRow = sqlx::query_as(
            "INSERT INTO events (board_id, task_id, kind, summary, data, actor, actor_id)
             VALUES (?, ?, ?, ?, ?, ?, ?) RETURNING *",
        )
        .bind(event.board_id)
        .bind(event.task_id)
        .bind(event.kind)
        .bind(&event.summary)
        .bind(event.data.to_string())
        .bind(&self.actor)
        .bind(self.actor_id)
        .fetch_one(&mut *self.tx)
        .await?;
        self.events.push(row.into());
        Ok(())
    }

    pub async fn commit(self, state: &AppState) -> Result<(), ApiError> {
        self.tx.commit().await?;
        state.events.publish(self.events);
        Ok(())
    }
}

/// The events after `id`, oldest first, at most `limit`.
pub async fn after(
    conn: &mut SqliteConnection,
    id: i64,
    limit: i64,
) -> Result<Vec<Event>, ApiError> {
    let rows: Vec<EventRow> =
        sqlx::query_as("SELECT * FROM events WHERE id > ? ORDER BY id LIMIT ?")
            .bind(id)
            .bind(limit)
            .fetch_all(conn)
            .await?;
    Ok(rows.into_iter().map(Event::from).collect())
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/events", get(list))
        .route("/events/stream", get(stream_events))
}

#[derive(Deserialize)]
struct ListQuery {
    board_id: Option<i64>,
    task_id: Option<i64>,
    /// Only events older than this one, by its id: how to page back.
    before: Option<i64>,
    limit: Option<i64>,
}

/// The latest events, or the latest before one of them, newest first; a board's, a task's, or all
/// of them.
async fn list(
    _: User,
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<Event>>, ApiError> {
    let rows: Vec<EventRow> = sqlx::query_as(
        "SELECT * FROM events WHERE (?1 IS NULL OR board_id = ?1) AND (?2 IS NULL OR task_id = ?2)
             AND (?3 IS NULL OR id < ?3)
         ORDER BY id DESC LIMIT ?4",
    )
    .bind(query.board_id)
    .bind(query.task_id)
    .bind(query.before)
    .bind(query.limit.unwrap_or(50).clamp(1, 500))
    .fetch_all(&state.db)
    .await?;
    Ok(Json(rows.into_iter().map(Event::from).collect()))
}

/// Every event as it happens, as server-sent events: `event` with the event as JSON, and
/// `resync` when this watcher fell behind and missed some (reload then); and `views` when the tabs
/// that other packages add to tasks changed. Each connection starts with `ready`, so a page loads
/// after it and misses nothing in between.
async fn stream_events(
    _: User,
    State(state): State<AppState>,
) -> Sse<impl Stream<Item = Result<sse::Event, Infallible>>> {
    let sources = (state.events.subscribe(), state.views.subscribe());
    let events = stream::unfold(sources, |(mut events, mut views)| async move {
        let message = tokio::select! {
            event = events.recv() => match event {
                Ok(event) => sse::Event::default()
                    .event("event")
                    .json_data(&event)
                    .unwrap_or_else(|_| sse::Event::default().event("resync").data("")),
                Err(RecvError::Lagged(_)) => sse::Event::default().event("resync").data(""),
                Err(RecvError::Closed) => return None,
            },
            Ok(()) = views.changed() => sse::Event::default().event("views").data(""),
        };
        Some((Ok(message), (events, views)))
    });
    let ready = stream::once(async { Ok(sse::Event::default().event("ready").data("")) });
    Sse::new(stream::StreamExt::chain(ready, events))
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(20)))
}
