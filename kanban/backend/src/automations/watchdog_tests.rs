//! The watchdog (see the module's docs): each way a step's session can stop, against a fake agent
//! whose sessions say what the test sets, and the limit of nudges.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use axum::{
    Router,
    body::{Body, to_bytes},
    extract::Path,
    http::{Method, Request, StatusCode},
    routing::{get, post},
};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::{AppState, agent::Agent, automations::Automations, events::Events, scripts::Scripts};

/// The fake agent's sessions: what each one's status says, and the messages sent to them.
#[derive(Default)]
struct Sessions {
    started: i64,
    status: HashMap<i64, Value>,
    messages: Vec<(i64, String)>,
    /// Answer messages with 409, as when someone wrote to the session first.
    busy: bool,
}

/// An agent package whose sessions run until the test says how they stopped. A message makes
/// its session run again. Its address.
async fn fake_agent(sessions: Arc<Mutex<Sessions>>) -> String {
    let (start, status, message) = (sessions.clone(), sessions.clone(), sessions);
    let app = Router::new()
        .route(
            "/api/automations/sessions",
            post(move |body: axum::Json<Value>| async move {
                // The kanban keeps its sessions until it deletes them.
                assert_eq!(body["saved"], true);
                let mut sessions = start.lock().unwrap();
                sessions.started += 1;
                let id = sessions.started;
                sessions.status.insert(id, running());
                axum::Json(json!({ "id": id }))
            }),
        )
        .route(
            "/api/automations/sessions/{id}",
            get(move |Path(id): Path<i64>| async move {
                axum::Json(status.lock().unwrap().status[&id].clone())
            })
            .delete(|| async { axum::Json(json!({})) }),
        )
        .route(
            "/api/automations/sessions/{id}/stop",
            post(|| async { axum::Json(json!({})) }),
        )
        .route(
            "/api/automations/sessions/{id}/messages",
            post(
                move |Path(id): Path<i64>, body: axum::Json<Value>| async move {
                    let mut sessions = message.lock().unwrap();
                    if sessions.busy {
                        let error = json!({ "error": "the session is busy" });
                        return (StatusCode::CONFLICT, axum::Json(error));
                    }
                    let text = body["text"].as_str().unwrap().to_owned();
                    sessions.messages.push((id, text));
                    sessions.status.insert(id, running());
                    (StatusCode::ACCEPTED, axum::Json(json!({})))
                },
            ),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{address}")
}

fn running() -> Value {
    json!({ "running": true, "waiting": false, "last_end": null, "last_error": null })
}

struct Kanban {
    app: Router,
    state: AppState,
    sessions: Arc<Mutex<Sessions>>,
    _dir: tempfile::TempDir,
    task: i64,
}

impl Kanban {
    /// A board whose Doing column runs one step, "Work", with the node's `config`, and a task
    /// put there, whose step has started.
    async fn new(config: Value) -> Self {
        let sessions = Arc::new(Mutex::new(Sessions::default()));
        let agent = fake_agent(sessions.clone()).await;
        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::open(&dir.path().join("board.db")).await.unwrap();
        let state = AppState {
            db,
            events: Events::new(),
            files: dir.path().to_path_buf().into(),
            automations: Arc::new(Automations::new(
                Agent::at(&agent),
                Scripts::at("http://127.0.0.1:9"),
                "kanban".into(),
            )),
            views: Default::default(),
        };
        let mut kanban = Self {
            app: crate::api::router(state.clone()),
            state,
            sessions,
            _dir: dir,
            task: 0,
        };
        let board = kanban
            .call(
                Method::POST,
                "/boards",
                json!({ "name": "W", "columns": [{ "name": "Doing", "done": false }] }),
            )
            .await;
        let board = board["id"].as_i64().unwrap();
        let view = kanban
            .call(Method::GET, &format!("/boards/{board}"), Value::Null)
            .await;
        let doing = view["columns"][0]["id"].as_i64().unwrap();
        let link =
            |from: &str, port: &str, to: &str| json!({ "from": from, "port": port, "to": to });
        kanban
            .call(
                Method::PUT,
                &format!("/columns/{doing}/pipeline"),
                json!({
                    "nodes": [
                        { "key": "start", "kind": "start" },
                        { "key": "work", "kind": "agent", "name": "Work", "config": config },
                    ],
                    "edges": [link("start", "next", "work")],
                }),
            )
            .await;
        let task = kanban
            .call(
                Method::POST,
                "/tasks",
                json!({ "board_id": board, "column_id": doing, "title": "T" }),
            )
            .await;
        kanban.task = task["id"].as_i64().unwrap();
        kanban.state.automations.catch_up(&kanban.state).await;
        assert_eq!(kanban.step().await["status"], "running");
        kanban
    }

    async fn call(&self, method: Method, path: &str, body: Value) -> Value {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("x-brxsys-user", "1")
            .header("x-brxsys-username", "alice")
            .header("content-type", "application/json")
            .body(if body.is_null() {
                Body::empty()
            } else {
                Body::from(body.to_string())
            })
            .unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        assert!(status.is_success(), "{path}: {status} {value}");
        value
    }

    /// The task's run, as the task's page gets it.
    async fn run(&self) -> Value {
        let runs = self
            .call(
                Method::GET,
                &format!("/tasks/{}/runs", self.task),
                Value::Null,
            )
            .await;
        runs[0].clone()
    }

    /// The run's one step.
    async fn step(&self) -> Value {
        let run = self.run().await;
        assert_eq!(run["steps"].as_array().unwrap().len(), 1);
        run["steps"][0].clone()
    }

    /// The session stops: `waiting` (for an approval, so still running), or how its run ended.
    fn stop(&self, how: &str, error: Option<&str>) {
        let status = if how == "waiting" {
            json!({ "running": true, "waiting": true, "last_end": null, "last_error": null })
        } else {
            json!({ "running": false, "waiting": false, "last_end": how, "last_error": error })
        };
        self.sessions.lock().unwrap().status.insert(1, status);
    }

    /// The automations check on the agents, as they do every few seconds.
    async fn check(&self) {
        self.state.automations.check_steps(&self.state).await;
    }

    /// The watchdog's messages so far.
    fn messages(&self) -> Vec<String> {
        let sessions = self.sessions.lock().unwrap();
        sessions
            .messages
            .iter()
            .map(|(session, text)| {
                assert_eq!(*session, 1);
                text.clone()
            })
            .collect()
    }

    /// The session stopped `seconds` ago, as the kanban saw it.
    async fn stopped_ago(&self, seconds: i64) {
        sqlx::query(
            "UPDATE run_steps
             SET stopped_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ? || ' seconds')
             WHERE stopped_at IS NOT NULL",
        )
        .bind(-seconds)
        .execute(&self.state.db)
        .await
        .unwrap();
    }

    /// What the task's history says about its steps, oldest first.
    async fn history(&self) -> Vec<String> {
        sqlx::query_scalar(
            "SELECT summary FROM events WHERE task_id = ? AND kind = 'run.step' ORDER BY id",
        )
        .bind(self.task)
        .fetch_all(&self.state.db)
        .await
        .unwrap()
    }

    async fn flag(&self) -> Value {
        self.call(Method::GET, &format!("/tasks/{}", self.task), Value::Null)
            .await["flag"]
            .clone()
    }
}

/// Waiting for an approval: a person answers, so the watchdog does nothing.
#[tokio::test]
async fn an_approval_is_left_to_a_person() {
    let k = Kanban::new(json!({})).await;
    k.stop("waiting", None);
    for _ in 0..3 {
        k.check().await;
    }
    assert!(k.messages().is_empty());
    let step = k.step().await;
    assert_eq!(step["status"], "running");
    assert_eq!(step["nudges"], 0);
}

/// The round limit: "go on" right away, counted, and in the history.
#[tokio::test]
async fn the_round_limit_goes_on_at_once() {
    let k = Kanban::new(json!({})).await;
    k.stop("round_limit", None);
    k.check().await;
    assert_eq!(k.messages(), ["go on"]);
    let step = k.step().await;
    assert_eq!(step["status"], "running");
    assert_eq!(step["nudges"], 1);
    let history = k.history().await;
    assert!(
        history
            .iter()
            .any(|said| said.ends_with("“Work” hit the round limit; the watchdog told it to go on")),
        "{history:?}"
    );
    // It runs again: nothing more until it stops again.
    k.check().await;
    assert_eq!(k.messages().len(), 1);
}

/// An error: "go on" after 30 s, then 2 min, then 10 min.
#[tokio::test]
async fn an_error_goes_on_after_a_backoff() {
    let k = Kanban::new(json!({ "max_nudges": 5 })).await;
    for (round, backoff) in [30, 120, 600, 600].into_iter().enumerate() {
        k.stop("error", Some("the provider is overloaded"));
        k.check().await;
        assert_eq!(k.step().await["status"], "waiting");
        assert_eq!(k.messages().len(), round, "not before the backoff");
        k.stopped_ago(backoff - 5).await;
        k.check().await;
        assert_eq!(k.messages().len(), round, "not before {backoff} s");
        k.stopped_ago(backoff + 1).await;
        k.check().await;
        assert_eq!(k.messages().len(), round + 1, "after {backoff} s");
        assert_eq!(k.messages()[round], "go on");
        let step = k.step().await;
        assert_eq!(step["status"], "running");
        assert_eq!(step["nudges"], round + 1);
    }
    let history = k.history().await;
    assert!(
        history.iter().any(|said| said.ends_with(
            "“Work” stopped on an error (the provider is overloaded); the watchdog told it to go \
             on after 2 min"
        )),
        "{history:?}"
    );
}

/// Ending its turn without a report: one nudge for each such stop.
#[tokio::test]
async fn an_ended_turn_gets_a_nudge() {
    let k = Kanban::new(json!({})).await;
    k.stop("end_turn", None);
    k.check().await;
    assert_eq!(k.messages(), [super::NUDGE]);
    assert!(super::NUDGE.contains("If you need a decision from a person, report failure"));
    assert_eq!(k.step().await["status"], "running");
    // It runs again: nothing more until it stops again.
    k.check().await;
    assert_eq!(k.messages().len(), 1);
    // It stops again: another.
    k.stop("end_turn", None);
    k.check().await;
    assert_eq!(k.messages().len(), 2);
    assert_eq!(k.step().await["nudges"], 2);
    // Reporting still finishes it.
    let token: String = sqlx::query_scalar("SELECT token FROM run_steps")
        .fetch_one(&k.state.db)
        .await
        .unwrap();
    let id = k.step().await["id"].as_i64().unwrap();
    k.call(
        Method::POST,
        &format!("/steps/{id}/finish"),
        json!({ "token": token, "outcome": "success", "summary": "done" }),
    )
    .await;
    assert_eq!(k.run().await["status"], "succeeded");
    // The history's data says each of these, for the task's page.
    let events = k
        .call(Method::GET, &format!("/events?task_id={}", k.task), Value::Null)
        .await;
    let mut steps: Vec<Value> = events
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["kind"] == "run.step")
        .map(|event| event["data"].clone())
        .collect();
    steps.reverse();
    let whats: Vec<_> = steps.iter().map(|data| data["what"].clone()).collect();
    assert_eq!(
        whats,
        ["started", "waiting", "nudged", "waiting", "nudged", "succeeded"]
    );
    assert!(steps.iter().all(|data| data["step"] == "Work" && data["step_id"] == id));
    assert_eq!(steps[2]["stopped_on"], "end_turn");
}

/// Stopped by someone on purpose: nothing, and not counted.
#[tokio::test]
async fn a_stop_on_purpose_is_left_alone() {
    let k = Kanban::new(json!({})).await;
    k.stop("stopped", None);
    k.check().await;
    k.stopped_ago(3600).await;
    k.check().await;
    assert!(k.messages().is_empty());
    let step = k.step().await;
    assert_eq!(step["status"], "waiting");
    assert_eq!(step["nudges"], 0);
    assert_eq!(k.run().await["status"], "running");
}

/// A step that keeps stopping ends flagged once it had all its nudges.
#[tokio::test]
async fn a_step_that_keeps_stopping_is_flagged() {
    let k = Kanban::new(json!({ "max_nudges": 2 })).await;
    for how in ["end_turn", "round_limit"] {
        k.stop(how, None);
        k.check().await;
    }
    assert_eq!(k.messages().len(), 2);
    k.stop("end_turn", None);
    k.check().await;
    assert_eq!(k.messages().len(), 2, "no third nudge");
    let run = k.run().await;
    assert_eq!(run["status"], "failed");
    assert_eq!(run["reason"], "“Work” stopped 3 times without reporting");
    assert_eq!(run["steps"][0]["status"], "stopped");
    assert_eq!(run["steps"][0]["nudges"], 2);
    assert_eq!(k.flag().await, "“Work” stopped 3 times without reporting");
}

/// `max_nudges: 0` turns the watchdog off: the step just waits, as before it.
#[tokio::test]
async fn no_nudges_turns_it_off() {
    let k = Kanban::new(json!({ "max_nudges": 0 })).await;
    for how in ["round_limit", "end_turn", "error"] {
        k.stop(how, None);
        k.check().await;
        k.stopped_ago(3600).await;
        k.check().await;
    }
    assert!(k.messages().is_empty());
    assert_eq!(k.step().await["status"], "waiting");
    assert_eq!(k.run().await["status"], "running");
    assert!(k.flag().await.is_null());
}

/// A message the agent refuses isn't counted, and the next check tries again.
#[tokio::test]
async fn a_refused_message_is_tried_again() {
    let k = Kanban::new(json!({})).await;
    k.sessions.lock().unwrap().busy = true;
    k.stop("round_limit", None);
    k.check().await;
    k.check().await;
    assert!(k.messages().is_empty());
    let step = k.step().await;
    assert_eq!(step["status"], "waiting");
    assert_eq!(step["nudges"], 0);
    k.sessions.lock().unwrap().busy = false;
    k.check().await;
    assert_eq!(k.messages(), ["go on"]);
    assert_eq!(k.step().await["nudges"], 1);
}

/// A step seen stopping before the watchdog kept the time counts its backoff from the first check.
#[tokio::test]
async fn an_old_stop_counts_from_now() {
    let k = Kanban::new(json!({})).await;
    k.stop("error", None);
    k.check().await;
    sqlx::query("UPDATE run_steps SET stopped_at = NULL")
        .execute(&k.state.db)
        .await
        .unwrap();
    k.check().await;
    assert!(k.messages().is_empty());
    let kept: Option<String> = sqlx::query_scalar("SELECT stopped_at FROM run_steps")
        .fetch_one(&k.state.db)
        .await
        .unwrap();
    assert!(kept.is_some());
    k.stopped_ago(31).await;
    k.check().await;
    assert_eq!(k.messages(), ["go on"]);
}
