//! A session's queue: messages (and compactions) the user sends while its run goes on. They're
//! kept in the database, so every page (and device) shows them, and sent one at a time, in order:
//! when a run ends with its turn finished, the next one starts a run of its own (see
//! [`drain`]). A run that was stopped or failed leaves the queue as it is, waiting for the user,
//! who can send any of them at once ([`send_now`], which stops the run that goes on) or remove it.
//!
//! The answer of a UI goes through the queue too (see `uis.rs`). It can't be removed, as the UI is
//! answered by then.

use std::time::Duration;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, get, post},
};
use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::FromRow;

use crate::{
    AppState, attachments,
    error::ApiError,
    sessions::{self, MAX_MESSAGE_LEN, ModelChoice, Sender},
    user::User,
};

/// How many messages a session's queue holds at most.
const MAX_QUEUED: i64 = 50;
/// How long sending a queued message now waits for the run it stops to end.
const STOP_TIMEOUT: Duration = Duration::from_secs(30);

/// A queued message, as the page shows it.
#[derive(Serialize, FromRow, Debug)]
pub struct Queued {
    id: i64,
    /// `message`, or `compact` with what the summary should focus on as its text (may be empty).
    kind: String,
    text: String,
    /// The blocks of the files attached to a message.
    #[sqlx(try_from = "String")]
    files: Files,
    /// The UI it's the user's answer of.
    ui_id: Option<i64>,
    created_at: String,
}

/// File blocks, kept as JSON.
#[derive(Serialize, Debug, Default)]
#[serde(transparent)]
struct Files(Vec<Value>);

impl TryFrom<String> for Files {
    type Error = serde_json::Error;

    fn try_from(json: String) -> Result<Self, Self::Error> {
        serde_json::from_str(&json).map(Self)
    }
}

/// A queued message with what's needed to send it.
#[derive(FromRow)]
struct Item {
    id: i64,
    session_id: i64,
    kind: String,
    text: String,
    #[sqlx(try_from = "String")]
    files: Files,
    #[sqlx(flatten)]
    model: ModelChoice,
    user_id: i64,
    /// The UI it's the user's answer of, and its name.
    ui_id: Option<i64>,
    ui_name: Option<String>,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/sessions/{id}/queue", get(list).post(add))
        .route("/sessions/{id}/queue/{item}", delete(remove))
        .route("/sessions/{id}/queue/{item}/send", post(send_now))
}

async fn list(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Vec<Queued>>, ApiError> {
    sessions::ensure_owned(&state.db, user, id).await?;
    Ok(Json(load(&state.db, id).await?))
}

async fn load(db: &sqlx::SqlitePool, session: i64) -> Result<Vec<Queued>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT id, kind, text, files, ui_id, created_at FROM queued_messages WHERE session_id = ?
         ORDER BY id",
    )
    .bind(session)
    .fetch_all(db)
    .await?)
}

#[derive(Deserialize)]
struct Add {
    /// `message` when left out.
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    text: String,
    /// The ids of the files attached to a message, in the file store.
    #[serde(default)]
    files: Vec<String>,
    /// What to send it with, as the page shows it when it's queued.
    #[serde(flatten)]
    model: ModelChoice,
}

#[derive(Serialize)]
pub struct Added {
    item: Queued,
    /// The session had no run, so the queue was sent on at once (this message, or one queued
    /// before it): the page follows the run.
    sent: bool,
    #[serde(skip)]
    is_own: bool,
}

impl Added {
    /// Whether this message was sent, and not one queued before it.
    pub fn is_sent(&self) -> bool {
        self.is_own
    }
}

/// Queues a message (or a compaction) of the user's. Checked as sending it would be, so that one
/// that can't be sent doesn't wait in the queue. When the session has no run (e.g. it ended just
/// now), it's sent at once.
async fn add(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<Add>,
) -> Result<(StatusCode, Json<Added>), ApiError> {
    let kind = body.kind.as_deref().unwrap_or("message");
    let added = enqueue(&state, user, id, kind, &body.text, &body.files, body.model).await?;
    Ok((StatusCode::CREATED, Json(added)))
}

/// Queues a message (or a compaction, by its `kind`) as [`add`] describes it.
pub async fn enqueue(
    state: &AppState,
    user: User,
    id: i64,
    kind: &str,
    text: &str,
    files: &[String],
    model: ModelChoice,
) -> Result<Added, ApiError> {
    let text = text.trim();
    match kind {
        "message" => sessions::check_message(text, files.len())?,
        "compact" if !files.is_empty() => {
            return Err(ApiError::BadRequest("a compaction takes no files".into()));
        }
        "compact" if text.len() > MAX_MESSAGE_LEN => {
            return Err(ApiError::BadRequest(format!(
                "instructions must be at most {MAX_MESSAGE_LEN} bytes"
            )));
        }
        "compact" => {}
        _ => {
            return Err(ApiError::BadRequest(
                "invalid kind: must be message or compact".into(),
            ));
        }
    }
    let model = sessions::validate_model(model)?;
    let (Some(provider), Some(model_id)) = (&model.provider, &model.model) else {
        return Err(ApiError::BadRequest("choose a model to send with".into()));
    };
    // Checked now, so that what's queued can be sent.
    let files = if files.is_empty() {
        Vec::new()
    } else {
        sessions::ensure_owned(&state.db, user, id).await?;
        attachments::resolve(state.tools.api(), files).await?
    };
    let files = Value::Array(files).to_string();

    let mut tx = state.db.begin().await?;
    // Writing first, so the transaction holds the write lock from the start (see `start_turn`).
    let item: Option<Queued> = sqlx::query_as(
        "INSERT INTO queued_messages (session_id, kind, text, files, provider, model, effort)
         SELECT id, ?, ?, ?, ?, ?, ? FROM sessions WHERE id = ? AND user_id = ?
         RETURNING id, kind, text, files, ui_id, created_at",
    )
    .bind(kind)
    .bind(text)
    .bind(files)
    .bind(provider)
    .bind(model_id)
    .bind(&model.effort)
    .bind(id)
    .bind(user.0)
    .fetch_optional(&mut *tx)
    .await?;
    let item = item.ok_or(ApiError::NotFound)?;
    check_room(&mut tx, id).await?;
    tx.commit().await?;

    let sent = send_next(state, id).await;
    let is_own = sent == Some(item.id);
    Ok(Added { item, sent: sent.is_some(), is_own })
}

/// Refuses what was just queued when the queue is over its limit.
async fn check_room(conn: &mut sqlx::SqliteConnection, session: i64) -> Result<(), ApiError> {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM queued_messages WHERE session_id = ?")
        .bind(session)
        .fetch_one(conn)
        .await?;
    if count > MAX_QUEUED {
        return Err(ApiError::Conflict(format!(
            "the queue is full: it holds at most {MAX_QUEUED} messages"
        )));
    }
    Ok(())
}

/// Sends the queue on after something was added, if the session has no run; whether it did. A run
/// that ended before it was queued didn't see it; one that ends after does, and sends it itself.
pub async fn send_on(state: &AppState, session: i64) -> bool {
    send_next(state, session).await.is_some()
}

/// The same, with the id of the message it sent.
async fn send_next(state: &AppState, session: i64) -> Option<i64> {
    if state.runs.is_running(session) {
        return None;
    }
    drain(state, session).await
}

/// Queues the user's answer of the UI `ui`, as text for the model, with the session's model. The
/// caller commits, then sends it on ([`send_on`]).
pub async fn add_answer(
    conn: &mut sqlx::SqliteConnection,
    session: i64,
    ui: i64,
    text: &str,
) -> Result<(), ApiError> {
    sqlx::query(
        "INSERT INTO queued_messages (session_id, kind, text, provider, model, effort, ui_id)
         SELECT id, 'message', ?, provider, model, effort, ? FROM sessions WHERE id = ?",
    )
    .bind(text)
    .bind(ui)
    .bind(session)
    .execute(&mut *conn)
    .await?;
    check_room(conn, session).await
}

async fn remove(
    user: User,
    State(state): State<AppState>,
    Path((id, item)): Path<(i64, i64)>,
) -> Result<StatusCode, ApiError> {
    sessions::ensure_owned(&state.db, user, id).await?;
    let removed = sqlx::query(
        "DELETE FROM queued_messages WHERE id = ? AND session_id = ? AND ui_id IS NULL",
    )
    .bind(item)
    .bind(id)
    .execute(&state.db)
    .await?
    .rows_affected();
    if removed == 0 {
        return Err(match fetch(&state.db, id, Some(item)).await? {
            Some(_) => ApiError::Conflict("an answer can't be taken back".into()),
            None => ApiError::NotFound,
        });
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Sends a queued message at once, ahead of the others: the session's run, if it has one, is
/// stopped first (what it said so far is kept), and the others wait for this one's run to end.
/// The page follows the run that answers it.
async fn send_now(
    user: User,
    State(state): State<AppState>,
    Path((id, item)): Path<(i64, i64)>,
) -> Result<StatusCode, ApiError> {
    sessions::ensure_owned(&state.db, user, id).await?;
    // Held throughout, so the run that's stopped can't send another queued message meanwhile.
    let _sending = state.runs.queue.lock().await;
    let item = fetch(&state.db, id, Some(item)).await?.ok_or(ApiError::NotFound)?;
    if state.runs.is_running(id) {
        // Asked before stopping it, so its end isn't missed.
        let mut ended = state.runs.ended();
        state.runs.stop(id);
        let stopped = tokio::time::timeout(STOP_TIMEOUT, async {
            while state.runs.is_running(id) {
                if ended.changed().await.is_err() {
                    break;
                }
            }
        })
        .await;
        if stopped.is_err() || state.runs.is_running(id) {
            return Err(ApiError::Conflict(
                "the reply on the way didn't stop in time; try again".into(),
            ));
        }
    }
    start(&state, &item).await?;
    forget(&state.db, item.id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Sends the session's next queued message, unless it has a run: the one its last run left, or
/// the one just queued. Messages that can't be sent any more (e.g. a compaction with nothing to
/// compact) are dropped, and the next one is tried. The id of the one sent, if one was.
/// Boxed, as a run's end calls it, and it starts runs itself.
pub fn drain(state: &AppState, session: i64) -> BoxFuture<'_, Option<i64>> {
    Box::pin(async move {
        let _sending = state.runs.queue.lock().await;
        loop {
            if state.runs.is_running(session) {
                return None;
            }
            let item = match fetch(&state.db, session, None).await {
                Ok(Some(item)) => item,
                Ok(None) => return None,
                Err(err) => {
                    tracing::error!(?err, session, "couldn't read the queue");
                    return None;
                }
            };
            let started = match start(state, &item).await {
                Ok(()) => true,
                Err(ApiError::BadRequest(reason)) => {
                    tracing::warn!(session, item = item.id, reason, "dropped a queued message");
                    false
                }
                Err(err) => {
                    // It stays queued, for the user to send or remove.
                    tracing::error!(?err, session, item = item.id, "couldn't send a queued message");
                    return None;
                }
            };
            if let Err(err) = forget(&state.db, item.id).await {
                tracing::error!(?err, session, item = item.id, "couldn't remove a queued message");
            }
            if started {
                return Some(item.id);
            }
        }
    })
}

/// The session's queued message `item`, or its first one.
async fn fetch(db: &sqlx::SqlitePool, session: i64, item: Option<i64>) -> Result<Option<Item>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT q.id, q.session_id, q.kind, q.text, q.files, q.provider, q.model, q.effort,
                s.user_id, q.ui_id, u.package || '/' || u.name AS ui_name
         FROM queued_messages q JOIN sessions s ON s.id = q.session_id
              LEFT JOIN uis u ON u.id = q.ui_id
         WHERE q.session_id = ? AND (? IS NULL OR q.id = ?) ORDER BY q.id LIMIT 1",
    )
    .bind(session)
    .bind(item)
    .bind(item)
    .fetch_optional(db)
    .await?)
}

/// Starts the run of a queued message. Nobody follows it from here: pages attach to it.
async fn start(state: &AppState, item: &Item) -> Result<(), ApiError> {
    let (user, session) = (User(item.user_id), item.session_id);
    // The streams that follow the runs are dropped: the runs go on without them.
    if item.kind == "compact" {
        let text = Some(item.text.as_str()).filter(|text| !text.is_empty());
        drop(sessions::start_compact(state, user, session, text, item.model.clone()).await?);
    } else {
        let files = item.files.0.clone();
        let model = item.model.clone();
        let sender = match (item.ui_id, &item.ui_name) {
            (Some(id), Some(name)) => Sender::Ui { id, name },
            _ => Sender::User,
        };
        drop(sessions::start_turn(state, user, session, &item.text, files, model, sender).await?);
    }
    Ok(())
}

async fn forget(db: &sqlx::SqlitePool, item: i64) -> Result<(), ApiError> {
    sqlx::query("DELETE FROM queued_messages WHERE id = ?")
        .bind(item)
        .execute(db)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use axum::{
        body::{Body, to_bytes},
        http::{Request, StatusCode},
    };
    use serde_json::{Value, json};
    use tower::ServiceExt;

    use crate::automations::tests::Agent;

    /// A session of user 1's whose run answers `text`.
    async fn started(agent: &Agent, text: &str) -> i64 {
        let start = json!({ "user": 1, "title": "queued", "text": text, "model": "Fake 1" });
        let (code, made) = agent.call("POST", "/automations/sessions", None, Some(start)).await;
        assert_eq!(code, StatusCode::CREATED, "{made}");
        made["id"].as_i64().unwrap()
    }

    async fn queue(agent: &Agent, id: i64, kind: &str, text: &str) -> (StatusCode, Value) {
        let body = json!({ "kind": kind, "text": text, "provider": "fake", "model": "fake-1" });
        agent.call("POST", &format!("/sessions/{id}/queue"), Some(1), Some(body)).await
    }

    /// The queue's texts.
    async fn queued(agent: &Agent, id: i64) -> Vec<String> {
        let (code, items) = agent.call("GET", &format!("/sessions/{id}/queue"), Some(1), None).await;
        assert_eq!(code, StatusCode::OK, "{items}");
        items
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["text"].as_str().unwrap().to_owned())
            .collect()
    }

    async fn ids(agent: &Agent, id: i64) -> Vec<i64> {
        let (_, items) = agent.call("GET", &format!("/sessions/{id}/queue"), Some(1), None).await;
        items.as_array().unwrap().iter().map(|item| item["id"].as_i64().unwrap()).collect()
    }

    /// Waits until the session has no run and nothing queued, as seen twice in a row: between two
    /// runs of the queue there's a moment without one.
    async fn settled(agent: &Agent, id: i64) {
        let mut calm = 0;
        for _ in 0..1000 {
            let running = agent.status(id).await["running"] == true;
            if !running && queued(agent, id).await.is_empty() {
                calm += 1;
                if calm == 2 {
                    return;
                }
            } else {
                calm = 0;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the queue of session {id} wasn't sent");
    }

    /// The user's texts in the session, in order: compaction summaries as `summary`.
    async fn said(agent: &Agent, id: i64) -> Vec<String> {
        agent
            .messages(id)
            .await
            .iter()
            .filter(|message| message["role"] == "user")
            .flat_map(|message| message["content"].as_array().unwrap().clone())
            .filter(|block| block["type"] == "text" && block["approvals"].is_null())
            .map(|block| match block["compaction"] == true {
                true => "summary".to_owned(),
                false => block["text"].as_str().unwrap().to_owned(),
            })
            .collect()
    }

    /// Messages and a compaction queued during a run are sent one by one, in order, once it ends;
    /// a page following the run hears that the next one started.
    #[tokio::test]
    async fn sends_the_queue_in_order_after_a_run() {
        let agent = Agent::new().await;
        let id = started(&agent, "sleep 300").await;
        // A page following the run.
        let request = Request::get(format!("/api/sessions/{id}/events"))
            .header("x-brxsys-user", "1")
            .body(Body::empty())
            .unwrap();
        let events = tokio::spawn(agent.router.clone().oneshot(request));

        for (kind, text) in [("message", "first"), ("compact", ""), ("message", " second ")] {
            let (code, added) = queue(&agent, id, kind, text).await;
            assert_eq!(code, StatusCode::CREATED, "{added}");
            assert_eq!(added["sent"], false, "the run still goes on");
            assert_eq!(added["item"]["kind"], kind);
        }
        assert_eq!(queued(&agent, id).await, ["first", "", "second"]);

        let response = events.await.unwrap().unwrap();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();
        assert!(body.contains("event: next"), "{body}");
        assert!(body.ends_with("event: done\ndata: {}\n\n"), "{body}");

        settled(&agent, id).await;
        assert_eq!(said(&agent, id).await, ["sleep 300", "first", "summary", "second"]);
    }

    /// A stopped run leaves the queue to the user. Sending one now stops the run that goes on and
    /// sends it ahead of the others, which follow once its run is over.
    #[tokio::test]
    async fn sends_one_now_and_keeps_the_queue_after_a_stop() {
        let agent = Agent::new().await;
        let id = started(&agent, "hang").await;
        queue(&agent, id, "message", "a").await;
        queue(&agent, id, "message", "b").await;
        let stop = format!("/sessions/{id}/stop");
        assert_eq!(agent.call("POST", &stop, Some(1), None).await.0, StatusCode::NO_CONTENT);
        assert_eq!(agent.ended(id).await["last_end"], "stopped");
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(queued(&agent, id).await, ["a", "b"], "not sent after a stop");

        assert_eq!(agent.send(id, "hang").await, StatusCode::ACCEPTED);
        let b = ids(&agent, id).await[1];
        let path = format!("/sessions/{id}/queue/{b}/send");
        assert_eq!(agent.call("POST", &path, Some(1), None).await.0, StatusCode::NO_CONTENT);
        settled(&agent, id).await;
        assert_eq!(said(&agent, id).await, ["hang", "hang", "b", "a"]);
        assert_eq!(agent.call("POST", &path, Some(1), None).await.0, StatusCode::NOT_FOUND, "sent");

        // Without a run, sending one now just sends it.
        let idle = started(&agent, "end").await;
        agent.ended(idle).await;
        queue(&agent, idle, "message", "hang").await; // Sent at once: it has no run.
        queue(&agent, idle, "message", "later").await;
        let later = ids(&agent, idle).await[0];
        let stop = format!("/sessions/{idle}/stop");
        agent.call("POST", &stop, Some(1), None).await;
        agent.ended(idle).await;
        let path = format!("/sessions/{idle}/queue/{later}/send");
        assert_eq!(agent.call("POST", &path, Some(1), None).await.0, StatusCode::NO_CONTENT);
        settled(&agent, idle).await;
        assert_eq!(said(&agent, idle).await, ["end", "hang", "later"]);
    }

    /// Queued without a run, it's sent at once; one that can't be sent any more is dropped.
    #[tokio::test]
    async fn sends_at_once_without_a_run() {
        let agent = Agent::new().await;
        let (_, made) = agent
            .call("POST", "/sessions", Some(1), Some(json!({ "title": "idle" })))
            .await;
        let id = made["id"].as_i64().unwrap();
        // Nothing to compact yet: dropped.
        let (code, added) = queue(&agent, id, "compact", "focus").await;
        assert_eq!((code, &added["sent"]), (StatusCode::CREATED, &json!(false)), "{added}");
        assert!(queued(&agent, id).await.is_empty());

        let (code, added) = queue(&agent, id, "message", "hello").await;
        assert_eq!((code, &added["sent"]), (StatusCode::CREATED, &json!(true)), "{added}");
        settled(&agent, id).await;
        assert_eq!(said(&agent, id).await, ["hello"]);
    }

    #[tokio::test]
    async fn refuses_what_cant_be_queued() {
        let agent = Agent::new().await;
        let id = started(&agent, "hang").await;
        let path = format!("/sessions/{id}/queue");
        for body in [
            json!({ "text": "  ", "provider": "fake", "model": "fake-1" }),
            json!({ "kind": "shout", "text": "hi", "provider": "fake", "model": "fake-1" }),
            json!({ "text": "hi" }),
            json!({ "text": "x".repeat(100_001), "provider": "fake", "model": "fake-1" }),
            json!({ "kind": "compact", "text": "x".repeat(100_001), "provider": "fake", "model": "fake-1" }),
        ] {
            let (code, error) = agent.call("POST", &path, Some(1), Some(body)).await;
            assert_eq!(code, StatusCode::BAD_REQUEST, "{error}");
        }
        // The kind defaults to a message.
        let body = json!({ "text": "hi", "provider": "fake", "model": "fake-1" });
        let (code, added) = agent.call("POST", &path, Some(1), Some(body.clone())).await;
        assert_eq!((code, added["item"]["kind"].as_str()), (StatusCode::CREATED, Some("message")));
        let item = added["item"]["id"].as_i64().unwrap();

        // Another user's session and queue aren't there for them.
        assert_eq!(agent.call("POST", &path, Some(2), Some(body.clone())).await.0, StatusCode::NOT_FOUND);
        assert_eq!(agent.call("GET", &path, Some(2), None).await.0, StatusCode::NOT_FOUND);
        let one = format!("/sessions/{id}/queue/{item}");
        assert_eq!(agent.call("DELETE", &one, Some(2), None).await.0, StatusCode::NOT_FOUND);
        let send = format!("{one}/send");
        assert_eq!(agent.call("POST", &send, Some(2), None).await.0, StatusCode::NOT_FOUND);
        // Nor in another session of theirs.
        let other = started(&agent, "end").await;
        let elsewhere = format!("/sessions/{other}/queue/{item}");
        assert_eq!(agent.call("DELETE", &elsewhere, Some(1), None).await.0, StatusCode::NOT_FOUND);

        // Full.
        for _ in 1..50 {
            assert_eq!(agent.call("POST", &path, Some(1), Some(body.clone())).await.0, StatusCode::CREATED);
        }
        assert_eq!(agent.call("POST", &path, Some(1), Some(body.clone())).await.0, StatusCode::CONFLICT);
        assert_eq!(queued(&agent, id).await.len(), 50);

        // Removed.
        assert_eq!(agent.call("DELETE", &one, Some(1), None).await.0, StatusCode::NO_CONTENT);
        assert_eq!(agent.call("DELETE", &one, Some(1), None).await.0, StatusCode::NOT_FOUND);
        assert_eq!(queued(&agent, id).await.len(), 49);

        // Deleting the session deletes its queue.
        let session = format!("/sessions/{id}");
        assert_eq!(agent.call("DELETE", &session, Some(1), None).await.0, StatusCode::NO_CONTENT);
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM queued_messages")
            .fetch_one(&agent.db)
            .await
            .unwrap();
        assert_eq!(left, 0);
    }
}
