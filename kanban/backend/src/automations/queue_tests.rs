//! The order the automations take tasks and steps in: tasks in flight, the board's line and the
//! boards' turns (see the module's docs). Each test is one of the examples of the task that made
//! it (#90 on the dev board), driven through the API with a fake agent; the steps are reported
//! with their tokens, as their sessions would.

use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, Mutex},
};

use axum::{
    Router,
    body::{Body, to_bytes},
    extract::Path,
    http::{Method, Request, StatusCode},
    routing::{get, post},
};
use futures_util::future::join_all;
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::{AppState, agent::Agent, automations::Automations, events::Events, scripts::Scripts};

/// What the fake agent saw: the sessions started, in order, whether each was started saved,
/// those that stopped without reporting, those deleted, and those whose subagents were stopped, with
/// how many sessions had started by then.
#[derive(Default)]
struct Seen {
    started: Vec<String>,
    saved: Vec<bool>,
    idle: HashSet<i64>,
    deleted: Vec<i64>,
    subagents_stopped: Vec<(i64, usize)>,
}

/// An agent package that starts sessions and does nothing in them. Its address.
async fn fake_agent(seen: Arc<Mutex<Seen>>) -> String {
    let (started, deleted, subagents) = (seen.clone(), seen.clone(), seen.clone());
    let app = Router::new()
        .route(
            "/api/automations/sessions",
            post(move |body: axum::Json<Value>| async move {
                let mut seen = started.lock().unwrap();
                seen.started
                    .push(body["title"].as_str().unwrap().to_owned());
                seen.saved.push(body["saved"] == true);
                axum::Json(json!({ "id": seen.started.len() }))
            }),
        )
        .route(
            "/api/automations/sessions/{id}",
            get(move |Path(id): Path<i64>| async move {
                let running = !seen.lock().unwrap().idle.contains(&id);
                axum::Json(json!({ "running": running }))
            })
            .delete(move |Path(id): Path<i64>| async move {
                deleted.lock().unwrap().deleted.push(id);
                axum::Json(json!({}))
            }),
        )
        .route(
            "/api/automations/sessions/{id}/stop",
            post(|| async { axum::Json(json!({})) }),
        )
        .route(
            "/api/automations/sessions/{id}/subagents/stop",
            post(move |Path(id): Path<i64>| async move {
                let mut seen = subagents.lock().unwrap();
                let started = seen.started.len();
                seen.subagents_stopped.push((id, started));
                StatusCode::NO_CONTENT
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{address}")
}

struct Kanban {
    app: Router,
    state: AppState,
    seen: Arc<Mutex<Seen>>,
    agent: String,
    dir: tempfile::TempDir,
}

/// The test board's columns.
struct Columns {
    todo: i64,
    doing: i64,
    review: i64,
    parked: i64,
}

impl Kanban {
    /// A kanban with no limits; each test sets its own.
    async fn new() -> Self {
        let seen = Arc::new(Mutex::new(Seen::default()));
        let agent = fake_agent(seen.clone()).await;
        let dir = tempfile::tempdir().unwrap();
        let (app, state) = Self::open(&agent, dir.path().to_path_buf()).await;
        let kanban = Self {
            app,
            state,
            seen,
            agent,
            dir,
        };
        kanban.limits(None, None, None).await;
        kanban
    }

    async fn open(agent: &str, dir: PathBuf) -> (Router, AppState) {
        let db = crate::db::open(&dir.join("board.db")).await.unwrap();
        let state = AppState {
            db,
            events: Events::new(),
            files: dir.into(),
            automations: Arc::new(Automations::new(
                Agent::at(agent),
                Scripts::at("http://127.0.0.1:9"),
                "kanban".into(),
            )),
            views: Default::default(),
        };
        (crate::api::router(state.clone()), state)
    }

    /// The kanban backend starting again on the same data.
    async fn restart(self) -> Self {
        let (app, state) = Self::open(&self.agent, self.dir.path().to_path_buf()).await;
        Self { app, state, ..self }
    }

    /// A call by alice, signed in.
    async fn call(&self, method: Method, path: &str, body: Value) -> Value {
        let alice = [("x-brxsys-user", "1"), ("x-brxsys-username", "alice")];
        self.call_as(&alice, method, path, body).await
    }

    /// A call with the identity headers the system's proxy sets.
    async fn call_as(
        &self,
        who: &[(&str, &str)],
        method: Method,
        path: &str,
        body: Value,
    ) -> Value {
        let (status, value) = self.send_as(who, method, path, body).await;
        assert!(status.is_success(), "{path}: {status} {value}");
        value
    }

    /// Like [`Self::call_as`], for a call that may be refused.
    async fn send_as(
        &self,
        who: &[(&str, &str)],
        method: Method,
        path: &str,
        body: Value,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder().method(method).uri(path);
        for (name, value) in who {
            request = request.header(*name, *value);
        }
        let request = request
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
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    /// Lets the automations act on what happened, as the app's loop does.
    async fn automate(&self) {
        self.state.automations.catch_up(&self.state).await;
    }

    async fn limits(&self, total: Option<i64>, board: Option<i64>, task: Option<i64>) {
        let body = json!({
            "max_agents": total, "max_agents_per_board": board, "max_agents_per_task": task,
        });
        self.call(Method::PATCH, "/settings", body).await;
        self.automate().await;
    }

    /// A board with the examples' columns and pipelines: Todo: Triage → In progress; In
    /// progress: Work → Review; Review: Push; Parked: none.
    async fn board(&self, name: &str) -> (i64, Columns) {
        let columns: Vec<Value> = ["Todo", "In progress", "Review", "Parked"]
            .iter()
            .map(|name| json!({ "name": name, "done": false }))
            .collect();
        let board = self
            .call(
                Method::POST,
                "/boards",
                json!({ "name": name, "columns": columns }),
            )
            .await;
        let id = board["id"].as_i64().unwrap();
        let view = self
            .call(Method::GET, &format!("/boards/{id}"), Value::Null)
            .await;
        let ids: Vec<i64> = view["columns"]
            .as_array()
            .unwrap()
            .iter()
            .map(|column| column["id"].as_i64().unwrap())
            .collect();
        let columns = Columns {
            todo: ids[0],
            doing: ids[1],
            review: ids[2],
            parked: ids[3],
        };
        self.pipeline(columns.todo, &["Triage"], Some(columns.doing))
            .await;
        self.pipeline(columns.doing, &["Work"], Some(columns.review))
            .await;
        self.pipeline(columns.review, &["Push"], None).await;
        (id, columns)
    }

    /// Sets a column's pipeline: the steps side by side, then (after an "all" join when there
    /// are several) a move to `then`, or nothing.
    async fn pipeline(&self, column: i64, steps: &[&str], then: Option<i64>) {
        let mut nodes = vec![json!({ "key": "start", "kind": "start" })];
        let mut edges = vec![];
        let link =
            |from: &str, port: &str, to: &str| json!({ "from": from, "port": port, "to": to });
        for step in steps {
            nodes.push(json!({ "key": step, "kind": "agent", "name": step }));
            edges.push(link("start", "next", step));
        }
        let mut last = steps[0];
        if steps.len() > 1 {
            nodes.push(json!({ "key": "join", "kind": "join", "config": { "mode": "all" } }));
            for step in steps {
                edges.push(link(step, "success", "join"));
            }
            last = "join";
        }
        if let Some(target) = then {
            nodes.push(json!({ "key": "move", "kind": "move", "target_column_id": target }));
            let port = if last == "join" { "next" } else { "success" };
            edges.push(link(last, port, "move"));
        }
        self.call(
            Method::PUT,
            &format!("/columns/{column}/pipeline"),
            json!({ "nodes": nodes, "edges": edges }),
        )
        .await;
    }

    /// A person puts a task at the bottom of a column; its id.
    async fn put(&self, board: i64, column: i64, title: &str) -> i64 {
        let task = self
            .call(
                Method::POST,
                "/tasks",
                json!({ "board_id": board, "column_id": column, "title": title }),
            )
            .await;
        self.automate().await;
        task["id"].as_i64().unwrap()
    }

    /// A person moves a task to a column, at `index`.
    async fn drag(&self, task: i64, column: i64, index: usize) {
        self.call(
            Method::POST,
            &format!("/tasks/{task}/move"),
            json!({ "column_id": column, "index": index }),
        )
        .await;
        self.automate().await;
    }

    /// The steps whose sessions run now, as "Step Task", sorted.
    async fn running(&self) -> Vec<String> {
        let mut running: Vec<String> = sqlx::query_scalar(
            "SELECT s.name || ' ' || COALESCE(t.title, '?') FROM run_steps s
                 JOIN runs r ON r.id = s.run_id LEFT JOIN tasks t ON t.id = r.task_id
             WHERE s.status IN ('running', 'waiting')",
        )
        .fetch_all(&self.state.db)
        .await
        .unwrap();
        running.sort();
        running
    }

    async fn assert_running(&self, expected: &[&str]) {
        let mut expected: Vec<String> = expected.iter().map(|s| s.to_string()).collect();
        expected.sort();
        assert_eq!(self.running().await, expected);
    }

    /// The sessions started so far, in order, as "Step Task".
    fn started(&self) -> Vec<String> {
        self.seen
            .lock()
            .unwrap()
            .started
            .iter()
            .map(|title| {
                // "#<id> <task> · <step>"
                let (task, step) = title.split_once(" · ").unwrap();
                let task = task.split_once(' ').unwrap().1;
                format!("{step} {task}")
            })
            .collect()
    }

    /// The going-on step of that name and task, with its token.
    async fn step(&self, step: &str, task: &str) -> (i64, String, i64) {
        sqlx::query_as(
            "SELECT s.id, s.token, s.session_id FROM run_steps s JOIN runs r ON r.id = s.run_id
                 JOIN tasks t ON t.id = r.task_id
             WHERE t.title = ? AND s.name = ? AND s.status IN ('running', 'waiting')",
        )
        .bind(task)
        .bind(step)
        .fetch_one(&self.state.db)
        .await
        .unwrap_or_else(|err| panic!("{step} {task} isn't going on: {err}"))
    }

    /// Reports how a step went, as its session would.
    async fn report(&self, step: &str, task: &str, outcome: &str) {
        let (id, token, _) = self.step(step, task).await;
        self.call(
            Method::POST,
            &format!("/steps/{id}/finish"),
            json!({ "token": token, "outcome": outcome, "summary": outcome }),
        )
        .await;
        self.automate().await;
    }

    async fn done(&self, step: &str, task: &str) {
        self.report(step, task, "success").await;
    }

    /// Reports each step as soon as it starts, until nothing runs.
    async fn run_through(&self) {
        while let Some(running) = self.running().await.first().cloned() {
            let (step, task) = running.split_once(' ').unwrap();
            assert_eq!(self.running().await.len(), 1, "one at a time");
            self.done(step, task).await;
        }
    }
}

const NONE: Option<i64> = None;

#[tokio::test]
async fn ex01_two_at_a_time_one_task_after_another() {
    let k = Kanban::new().await;
    k.limits(NONE, Some(2), NONE).await;
    let (b, c) = k.board("X").await;
    for title in ["A", "B", "C"] {
        k.put(b, c.todo, title).await;
    }
    k.assert_running(&["Triage A", "Triage B"]).await;
    k.done("Triage", "A").await;
    k.assert_running(&["Work A", "Triage B"]).await;
    k.done("Triage", "B").await;
    k.assert_running(&["Work A", "Work B"]).await;
    k.done("Work", "A").await;
    k.assert_running(&["Push A", "Work B"]).await;
    k.done("Work", "B").await;
    k.assert_running(&["Push A", "Push B"]).await;
    k.done("Push", "A").await;
    k.assert_running(&["Triage C", "Push B"]).await;
    k.done("Push", "B").await;
    k.assert_running(&["Triage C"]).await;
    k.done("Triage", "C").await;
    k.assert_running(&["Work C"]).await;
    k.done("Work", "C").await;
    k.assert_running(&["Push C"]).await;
    k.done("Push", "C").await;
    k.assert_running(&[]).await;
}

#[tokio::test]
async fn ex02_one_task_at_a_time() {
    let k = Kanban::new().await;
    k.limits(NONE, Some(1), NONE).await;
    let (b, c) = k.board("X").await;
    for title in ["A", "B", "C"] {
        k.put(b, c.todo, title).await;
    }
    k.run_through().await;
    assert_eq!(
        k.started(),
        [
            "Triage A", "Work A", "Push A", "Triage B", "Work B", "Push B", "Triage C", "Work C",
            "Push C"
        ]
    );
}

#[tokio::test]
async fn ex03_in_total_with_parallel_steps() {
    let k = Kanban::new().await;
    k.limits(Some(3), Some(2), NONE).await;
    let (b, c) = k.board("X").await;
    k.pipeline(c.doing, &["Build", "Docs"], Some(c.review))
        .await;
    k.put(b, c.doing, "A").await;
    k.put(b, c.doing, "B").await;
    k.assert_running(&["Build A", "Docs A", "Build B"]).await;
    k.done("Build", "A").await;
    k.assert_running(&["Docs A", "Build B", "Docs B"]).await;
    k.done("Docs", "A").await;
    k.assert_running(&["Build B", "Docs B", "Push A"]).await;
}

#[tokio::test]
async fn ex04_per_task_with_parallel_steps() {
    let k = Kanban::new().await;
    k.limits(NONE, Some(2), Some(2)).await;
    let (b, c) = k.board("X").await;
    k.pipeline(c.doing, &["S1", "S2", "S3"], Some(c.review))
        .await;
    k.put(b, c.doing, "A").await;
    k.put(b, c.doing, "B").await;
    k.assert_running(&["S1 A", "S2 A", "S1 B", "S2 B"]).await;
    k.done("S1", "A").await;
    k.assert_running(&["S2 A", "S3 A", "S1 B", "S2 B"]).await;
    k.done("S1", "B").await;
    k.assert_running(&["S2 A", "S3 A", "S2 B", "S3 B"]).await;
}

#[tokio::test]
async fn ex05_in_total_and_per_task_together() {
    let k = Kanban::new().await;
    k.limits(Some(3), Some(2), Some(2)).await;
    let (b, c) = k.board("X").await;
    k.pipeline(c.doing, &["S1", "S2", "S3"], Some(c.review))
        .await;
    k.put(b, c.doing, "A").await;
    k.put(b, c.doing, "B").await;
    k.assert_running(&["S1 A", "S2 A", "S1 B"]).await;
    k.done("S1", "A").await;
    k.assert_running(&["S2 A", "S3 A", "S1 B"]).await;
    k.done("S2", "A").await;
    k.assert_running(&["S3 A", "S1 B", "S2 B"]).await;
    k.done("S1", "B").await;
    k.assert_running(&["S3 A", "S2 B", "S3 B"]).await;
}

#[tokio::test]
async fn ex06_tasks_in_flight_also_go_right_to_left() {
    let k = Kanban::new().await;
    k.limits(Some(2), Some(2), NONE).await;
    let (b, c) = k.board("X").await;
    k.put(b, c.todo, "A").await;
    k.put(b, c.doing, "B").await;
    k.assert_running(&["Triage A", "Work B"]).await;
    k.limits(Some(1), Some(2), NONE).await;
    k.done("Triage", "A").await;
    k.assert_running(&["Work B"]).await;
    k.done("Work", "B").await;
    k.assert_running(&["Push B"]).await;
    k.done("Push", "B").await;
    k.assert_running(&["Work A"]).await;
}

#[tokio::test]
async fn ex07_the_line_goes_right_to_left_and_top_to_bottom() {
    let k = Kanban::new().await;
    k.limits(NONE, Some(1), NONE).await;
    let (b, c) = k.board("X").await;
    k.put(b, c.todo, "A").await;
    k.assert_running(&["Triage A"]).await;
    k.put(b, c.todo, "C").await;
    k.put(b, c.doing, "E").await;
    k.put(b, c.review, "D1").await;
    k.put(b, c.review, "D2").await;
    k.run_through().await;
    assert_eq!(
        k.started(),
        [
            "Triage A", "Work A", "Push A", "Push D1", "Push D2", "Work E", "Push E", "Triage C",
            "Work C", "Push C"
        ]
    );
}

#[tokio::test]
async fn ex08_reordering_a_waiting_card() {
    let k = Kanban::new().await;
    k.limits(NONE, Some(1), NONE).await;
    let (b, c) = k.board("X").await;
    k.put(b, c.todo, "A").await;
    k.put(b, c.todo, "C").await;
    let d = k.put(b, c.todo, "D").await;
    k.assert_running(&["Triage A"]).await;
    k.drag(d, c.todo, 1).await;
    k.done("Triage", "A").await;
    k.done("Work", "A").await;
    k.done("Push", "A").await;
    k.assert_running(&["Triage D"]).await;
}

#[tokio::test]
async fn ex09_a_flagged_task_frees_its_slot() {
    let k = Kanban::new().await;
    k.limits(NONE, Some(1), NONE).await;
    let (b, c) = k.board("X").await;
    let a = k.put(b, c.todo, "A").await;
    k.put(b, c.todo, "C").await;
    k.report("Triage", "A", "failure").await;
    k.assert_running(&["Triage C"]).await;
    let task = k
        .call(Method::GET, &format!("/tasks/{a}"), Value::Null)
        .await;
    assert!(task["flag"].is_string());
    assert_eq!(task["column_id"], c.todo);
}

#[tokio::test]
async fn ex10_a_column_without_automation_frees_the_slot() {
    let k = Kanban::new().await;
    k.limits(NONE, Some(1), NONE).await;
    let (b, c) = k.board("X").await;
    k.pipeline(c.todo, &["Triage"], Some(c.parked)).await;
    let a = k.put(b, c.todo, "A").await;
    k.put(b, c.todo, "C").await;
    k.done("Triage", "A").await;
    k.assert_running(&["Triage C"]).await;
    let task = k
        .call(Method::GET, &format!("/tasks/{a}"), Value::Null)
        .await;
    assert_eq!(task["column_id"], c.parked);
}

#[tokio::test]
async fn ex11_a_step_waiting_for_an_answer_keeps_the_slot() {
    let k = Kanban::new().await;
    k.limits(NONE, Some(1), NONE).await;
    let (b, c) = k.board("X").await;
    k.put(b, c.todo, "A").await;
    k.put(b, c.todo, "C").await;
    let (_, _, session) = k.step("Triage", "A").await;
    k.seen.lock().unwrap().idle.insert(session);
    for _ in 0..3 {
        k.state.automations.check_steps(&k.state).await;
        k.automate().await;
    }
    let status: String = sqlx::query_scalar("SELECT status FROM run_steps WHERE session_id = ?")
        .bind(session)
        .fetch_one(&k.state.db)
        .await
        .unwrap();
    assert_eq!(status, "waiting");
    k.assert_running(&["Triage A"]).await;
    k.done("Triage", "A").await;
    k.assert_running(&["Work A"]).await;
}

#[tokio::test]
async fn ex12_a_person_moving_a_task_in_flight_puts_it_back_in_the_line() {
    for above in [false, true] {
        let k = Kanban::new().await;
        k.limits(NONE, Some(1), NONE).await;
        let (b, c) = k.board("X").await;
        let a = k.put(b, c.review, "A").await;
        k.put(b, c.doing, "E").await;
        k.assert_running(&["Push A"]).await;
        k.drag(a, c.doing, if above { 0 } else { 1 }).await;
        if above {
            k.assert_running(&["Work A"]).await;
            continue;
        }
        k.assert_running(&["Work E"]).await;
        k.done("Work", "E").await;
        k.assert_running(&["Push E"]).await;
        k.done("Push", "E").await;
        k.assert_running(&["Work A"]).await;
    }
}

#[tokio::test]
async fn ex13_deleting_or_moving_a_task_off_the_board_frees_the_slot() {
    for delete in [true, false] {
        let k = Kanban::new().await;
        k.limits(NONE, Some(1), NONE).await;
        let (b, c) = k.board("X").await;
        let (_, other) = k.board("Y").await;
        k.pipeline(other.parked, &["Elsewhere"], None).await;
        let a = k.put(b, c.todo, "A").await;
        k.put(b, c.todo, "C").await;
        k.assert_running(&["Triage A"]).await;
        if delete {
            k.call(Method::DELETE, &format!("/tasks/{a}"), Value::Null)
                .await;
            k.automate().await;
            k.assert_running(&["Triage C"]).await;
        } else {
            // On its new board it waits in that board's line: alone there, it gets in.
            k.drag(a, other.parked, 0).await;
            k.assert_running(&["Elsewhere A", "Triage C"]).await;
        }
    }
}

#[tokio::test]
async fn ex14_boards_take_turns() {
    let k = Kanban::new().await;
    k.limits(Some(1), NONE, NONE).await;
    let (x, cx) = k.board("X").await;
    let (y, cy) = k.board("Y").await;
    assert!(x < y);
    for c in [&cx, &cy] {
        k.pipeline(c.todo, &["Triage"], None).await;
    }
    for title in ["A1", "A2", "A3"] {
        k.put(x, cx.todo, title).await;
    }
    k.put(y, cy.todo, "B1").await;
    k.run_through().await;
    assert_eq!(
        k.started(),
        ["Triage A1", "Triage B1", "Triage A2", "Triage A3"]
    );
}

#[tokio::test]
async fn ex15_the_turn_survives_a_restart() {
    let k = Kanban::new().await;
    k.limits(Some(1), NONE, NONE).await;
    let (x, cx) = k.board("X").await;
    let (y, cy) = k.board("Y").await;
    for c in [&cx, &cy] {
        k.pipeline(c.todo, &["Triage"], None).await;
    }
    k.put(x, cx.todo, "A1").await;
    k.put(x, cx.todo, "A2").await;
    k.put(y, cy.todo, "B1").await;
    k.put(y, cy.todo, "B2").await;
    k.assert_running(&["Triage A1"]).await;
    let k = k.restart().await;
    k.done("Triage", "A1").await;
    k.assert_running(&["Triage B1"]).await;
}

#[tokio::test]
async fn ex16_the_limit_per_board_counts_tasks() {
    let k = Kanban::new().await;
    k.limits(Some(1), Some(2), NONE).await;
    let events = k.call(Method::GET, "/events", Value::Null).await;
    assert_eq!(
        events[0]["summary"],
        "set the agent limits to 1 session in total, 2 tasks per board and no limit per task"
    );
    let (b, c) = k.board("X").await;
    k.put(b, c.todo, "A").await;
    k.put(b, c.todo, "B").await;
    k.put(b, c.todo, "C").await;
    k.assert_running(&["Triage A"]).await;
    k.done("Triage", "A").await;
    // A's next step comes first: it's in flight, B only waits for a slot.
    k.assert_running(&["Work A"]).await;
}

// Who a move or create starts a run as (#89 on the dev board): the user who made it, also when a
// package (the agent's `brx_request` tool) makes it for them; a package's move without a user
// flags the task instead.

/// The agent's session 7, acting for bob.
const BOB_VIA_AGENT: [(&str, &str); 4] = [
    ("x-brxsys-user", "2"),
    ("x-brxsys-username", "bob"),
    ("x-brxsys-source-pkg", "agent"),
    ("x-brxsys-session", "7"),
];

/// A VM's `curl`, with its environment provider's package key: no user.
const VM: [(&str, &str); 1] = [("x-brxsys-source-pkg", "environment-incus")];

impl Kanban {
    /// The users of the task's runs, oldest first.
    async fn run_users(&self, task: i64) -> Vec<(i64, String)> {
        sqlx::query_as("SELECT user_id, username FROM runs WHERE task_id = ? ORDER BY id")
            .bind(task)
            .fetch_all(&self.state.db)
            .await
            .unwrap()
    }

    async fn flag(&self, task: i64) -> Option<String> {
        sqlx::query_scalar("SELECT flag FROM tasks WHERE id = ?")
            .bind(task)
            .fetch_one(&self.state.db)
            .await
            .unwrap()
    }

    /// The task's events of that kind, oldest first, as (actor, summary, data).
    async fn events_of(&self, task: i64, kind: &str) -> Vec<(String, String, Value)> {
        let rows: Vec<(String, String, String)> = sqlx::query_as(
            "SELECT actor, summary, data FROM events WHERE task_id = ? AND kind = ? ORDER BY id",
        )
        .bind(task)
        .bind(kind)
        .fetch_all(&self.state.db)
        .await
        .unwrap();
        rows.into_iter()
            .map(|(actor, summary, data)| (actor, summary, serde_json::from_str(&data).unwrap()))
            .collect()
    }

    async fn move_as(&self, who: &[(&str, &str)], task: i64, column: i64) -> Value {
        let moved = self
            .call_as(
                who,
                Method::POST,
                &format!("/tasks/{task}/move"),
                json!({ "column_id": column, "index": 0 }),
            )
            .await;
        self.automate().await;
        moved
    }

    async fn create_as(&self, who: &[(&str, &str)], board: i64, column: i64, title: &str) -> i64 {
        let task = self
            .call_as(
                who,
                Method::POST,
                "/tasks",
                json!({ "board_id": board, "column_id": column, "title": title }),
            )
            .await;
        self.automate().await;
        task["id"].as_i64().unwrap()
    }
}

#[tokio::test]
async fn a_move_for_a_user_runs_as_them_and_names_the_session() {
    let k = Kanban::new().await;
    let (b, c) = k.board("X").await;
    let task = k.create_as(&BOB_VIA_AGENT, b, c.parked, "A").await;
    k.move_as(&BOB_VIA_AGENT, task, c.todo).await;
    k.assert_running(&["Triage A"]).await;
    assert_eq!(k.run_users(task).await, [(2, "bob".to_owned())]);
    let moves = k.events_of(task, "task.moved").await;
    let (actor, summary, data) = &moves[0];
    assert_eq!(actor, "bob");
    assert!(summary.ends_with("(via agent session 7)"), "{summary}");
    assert_eq!(data["session"], 7);
    assert_eq!(data["via"], "agent");
    assert_eq!(k.flag(task).await, None);
}

#[tokio::test]
async fn a_create_for_a_user_in_a_pipeline_column_runs_as_them() {
    let k = Kanban::new().await;
    let (b, c) = k.board("X").await;
    let task = k.create_as(&BOB_VIA_AGENT, b, c.todo, "A").await;
    k.assert_running(&["Triage A"]).await;
    assert_eq!(k.run_users(task).await, [(2, "bob".to_owned())]);
    let (_, summary, data) = &k.events_of(task, "task.created").await[0];
    assert!(summary.ends_with("(via agent session 7)"), "{summary}");
    assert_eq!(data["session"], 7);
}

#[tokio::test]
async fn a_move_for_a_user_to_another_board_runs_there_as_them() {
    let k = Kanban::new().await;
    let (x, cx) = k.board("X").await;
    let (_, cy) = k.board("Y").await;
    let task = k.put(x, cx.parked, "A").await;
    k.move_as(&BOB_VIA_AGENT, task, cy.todo).await;
    k.assert_running(&["Triage A"]).await;
    assert_eq!(k.run_users(task).await, [(2, "bob".to_owned())]);
}

#[tokio::test]
async fn a_package_create_without_a_user_flags_the_task() {
    let k = Kanban::new().await;
    let (b, c) = k.board("X").await;
    let body = json!({ "board_id": b, "column_id": c.todo, "title": "A" });
    let created = k.call_as(&VM, Method::POST, "/tasks", body).await;
    let task = created["id"].as_i64().unwrap();
    let flag = "Automation didn't start: the move had no user (moved by environment-incus). \
        Start it in the task's Execution tab.";
    // The caller learns it at once, from the answer.
    assert_eq!(created["flag"], flag);
    k.automate().await;
    k.assert_running(&[]).await;
    assert!(k.run_users(task).await.is_empty());
    assert_eq!(k.flag(task).await.as_deref(), Some(flag));
    let flagged = k.events_of(task, "task.flagged").await;
    assert_eq!(flagged.len(), 1);
    assert_eq!(flagged[0].0, "environment-incus");
}

#[tokio::test]
async fn a_package_move_without_a_user_flags_the_task_even_after_a_run() {
    let k = Kanban::new().await;
    let (b, c) = k.board("X").await;
    // Alice's run went through before: no falling back to her.
    let task = k.put(b, c.review, "A").await;
    k.done("Push", "A").await;
    let moved = k.move_as(&VM, task, c.todo).await;
    assert!(
        moved["flag"]
            .as_str()
            .unwrap()
            .starts_with("Automation didn't start")
    );
    k.assert_running(&[]).await;
    assert_eq!(k.run_users(task).await, [(1, "alice".to_owned())]);
    assert!(
        k.flag(task)
            .await
            .unwrap()
            .starts_with("Automation didn't start")
    );

    // Moving it again by hand starts it, and leaving the column cleared the flag.
    k.drag(task, c.parked, 0).await;
    assert_eq!(k.flag(task).await, None);
    k.drag(task, c.todo, 0).await;
    k.assert_running(&["Triage A"]).await;
    assert_eq!(k.flag(task).await, None);
}

#[tokio::test]
async fn an_automations_own_move_runs_as_its_runs_user() {
    let k = Kanban::new().await;
    let (b, c) = k.board("X").await;
    let task = k.create_as(&BOB_VIA_AGENT, b, c.todo, "A").await;
    k.done("Triage", "A").await;
    k.assert_running(&["Work A"]).await;
    assert_eq!(
        k.run_users(task).await,
        [(2, "bob".to_owned()), (2, "bob".to_owned())]
    );
}

#[tokio::test]
async fn a_hand_move_out_and_back_before_the_automation_reads_a_package_move_starts_it() {
    let k = Kanban::new().await;
    let (b, c) = k.board("X").await;
    let task = k.put(b, c.parked, "A").await;
    // All three moves happen before the automation reads any of them.
    let alice = [("x-brxsys-user", "1"), ("x-brxsys-username", "alice")];
    for (who, column) in [(&VM[..], c.todo), (&alice, c.parked), (&alice, c.todo)] {
        let body = json!({ "column_id": column, "index": 0 });
        k.call_as(who, Method::POST, &format!("/tasks/{task}/move"), body)
            .await;
    }
    k.automate().await;
    k.assert_running(&["Triage A"]).await;
    assert_eq!(k.flag(task).await, None);
}

#[tokio::test]
async fn a_package_reorder_in_a_pipelines_column_doesnt_flag() {
    let k = Kanban::new().await;
    let (b, c) = k.board("X").await;
    let task = k.put(b, c.todo, "A").await;
    k.put(b, c.todo, "B").await;
    let moved = k.move_as(&VM, task, c.todo).await;
    assert!(moved["flag"].is_null(), "{moved}");
    assert!(k.events_of(task, "task.flagged").await.is_empty());
}

#[tokio::test]
async fn step_sessions_are_saved_and_deleted_with_their_task() {
    let k = Kanban::new().await;
    let columns = [json!({ "name": "Todo" }), json!({ "name": "Done", "done": true })];
    let board = k
        .call(
            Method::POST,
            "/boards",
            json!({ "name": "S", "columns": columns }),
        )
        .await;
    let b = board["id"].as_i64().unwrap();
    let view = k
        .call(Method::GET, &format!("/boards/{b}"), Value::Null)
        .await;
    let (todo, done) = (
        view["columns"][0]["id"].as_i64().unwrap(),
        view["columns"][1]["id"].as_i64().unwrap(),
    );
    k.pipeline(todo, &["Triage"], None).await;

    // The agent keeps them, as its cleanup takes only unsaved sessions...
    let a = k.put(b, todo, "A").await;
    let c = k.put(b, todo, "C").await;
    k.assert_running(&["Triage A", "Triage C"]).await;
    assert_eq!(k.seen.lock().unwrap().saved, [true, true]);
    let (_, _, session_a) = k.step("Triage", "A").await;
    let (_, _, session_c) = k.step("Triage", "C").await;

    // ...until the kanban deletes them: when the task is done, or deleted.
    k.drag(a, done, 0).await;
    assert_eq!(k.seen.lock().unwrap().deleted, [session_a]);
    // The pages showing them are told, once the steps say so.
    let runs = k
        .call(Method::GET, &format!("/tasks/{a}/runs"), Value::Null)
        .await;
    assert_eq!(runs[0]["steps"][0]["session_removed"], true);
    let events = k
        .call(Method::GET, &format!("/events?task_id={a}"), Value::Null)
        .await;
    let told = |event: &&Value| event["kind"] == "run.sessions_removed";
    assert_eq!(events.as_array().unwrap().iter().filter(told).count(), 1);
    k.call(Method::DELETE, &format!("/tasks/{c}"), Value::Null)
        .await;
    k.automate().await;
    assert_eq!(k.seen.lock().unwrap().deleted, [session_a, session_c]);
}

/// A step's subagents would go on after its answer, beside the next step.
#[tokio::test]
async fn a_steps_subagents_stop_before_the_next_step_starts() {
    let k = Kanban::new().await;
    let (b, c) = k.board("B").await;
    k.pipeline(c.todo, &["Build"], Some(c.doing)).await;
    k.pipeline(c.doing, &["Check"], None).await;
    k.put(b, c.todo, "A").await;
    let (_, _, build) = k.step("Build", "A").await;
    assert!(k.seen.lock().unwrap().subagents_stopped.is_empty());
    k.done("Build", "A").await;
    k.assert_running(&["Check A"]).await;
    // Only the first step's session had started when they were stopped.
    assert_eq!(k.seen.lock().unwrap().subagents_stopped, [(build, 1)]);
    // One that failed too.
    let (_, _, check) = k.step("Check", "A").await;
    k.report("Check", "A", "failure").await;
    assert_eq!(k.seen.lock().unwrap().subagents_stopped, [(build, 1), (check, 2)]);
}

// Running a column's pipeline again by hand.

const ALICE: [(&str, &str); 2] = [("x-brxsys-user", "1"), ("x-brxsys-username", "alice")];

impl Kanban {
    async fn run_again(&self, who: &[(&str, &str)], task: i64) -> (StatusCode, Value) {
        let path = format!("/tasks/{task}/runs");
        let answer = self.send_as(who, Method::POST, &path, Value::Null).await;
        self.automate().await;
        answer
    }

    /// The call is refused with this status and reason, and starts nothing.
    async fn assert_refused(&self, who: &[(&str, &str)], task: i64, status: u16, why: &str) {
        let before = self.run_users(task).await.len();
        let (refused, answer) = self.run_again(who, task).await;
        assert_eq!((refused.as_u16(), &answer["error"]), (status, &json!(why)));
        assert_eq!(self.run_users(task).await.len(), before);
    }
}

#[tokio::test]
async fn a_failed_run_starts_again_as_the_one_who_asked() {
    let k = Kanban::new().await;
    let (b, c) = k.board("X").await;
    let a = k.put(b, c.doing, "A").await;
    k.report("Work", "A", "failure").await;
    assert!(k.flag(a).await.is_some());
    // The pipeline as it is now, not as it was.
    k.pipeline(c.doing, &["Rework"], Some(c.review)).await;

    let (status, run) = k.run_again(&BOB_VIA_AGENT, a).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(run["status"], "running");
    assert_eq!(run["column_id"], c.doing);
    assert_eq!(k.flag(a).await, None);
    k.assert_running(&["Rework A"]).await;
    assert_eq!(
        k.run_users(a).await,
        [(1, "alice".into()), (2, "bob".into())]
    );
    let events = k.events_of(a, "run.started").await;
    assert_eq!(events[0].2.get("by_hand"), None);
    let (actor, summary, data) = &events[1];
    assert_eq!(actor, "bob");
    assert!(summary.contains(" again "), "{summary}");
    assert_eq!(data["run_id"], run["id"]);
    assert_eq!(data["by_hand"], true);
    assert_eq!(data["again"], true);
    assert_eq!(data["via"], "agent");
    assert_eq!(data["session"], 7);

    // It goes on like any other.
    k.done("Rework", "A").await;
    k.assert_running(&["Push A"]).await;
}

#[tokio::test]
async fn running_again_is_refused_with_the_reason() {
    let k = Kanban::new().await;
    let (b, c) = k.board("X").await;
    let a = k.put(b, c.doing, "A").await;
    let runs = k
        .call(Method::GET, &format!("/tasks/{a}/runs"), Value::Null)
        .await;
    let why = format!("run {} of #{a} is still going on", runs[0]["id"]);
    k.assert_refused(&ALICE, a, 409, &why).await;
    k.assert_running(&["Work A"]).await;

    k.report("Work", "A", "failure").await;
    let why = "only a user can start an automation: its steps run as that user";
    k.assert_refused(&VM, a, 400, why).await;
    assert!(k.flag(a).await.is_some(), "a refusal leaves the flag");

    k.drag(a, c.parked, 0).await;
    k.assert_refused(&ALICE, a, 400, "Parked has no pipeline to run")
        .await;
    k.assert_refused(&ALICE, a + 1, 404, "not found").await;
}

#[tokio::test]
async fn calls_at_once_start_one_run() {
    let k = Kanban::new().await;
    let (b, c) = k.board("X").await;
    let a = k.put(b, c.doing, "A").await;
    k.report("Work", "A", "failure").await;
    let answers = join_all((0..5).map(|_| k.run_again(&ALICE, a))).await;
    let count = |of| answers.iter().filter(|(status, _)| *status == of).count();
    assert_eq!(count(StatusCode::CREATED), 1);
    assert_eq!(count(StatusCode::CONFLICT), 4);
    assert_eq!(k.run_users(a).await.len(), 2);
    assert_eq!(k.started(), ["Work A", "Work A"]);
}

#[tokio::test]
async fn a_move_not_acted_on_yet_comes_before_running_again() {
    let k = Kanban::new().await;
    let (b, c) = k.board("X").await;
    let a = k.put(b, c.parked, "A").await;
    // Not `drag`, which lets the automations act.
    k.call(
        Method::POST,
        &format!("/tasks/{a}/move"),
        json!({ "column_id": c.doing, "index": 0 }),
    )
    .await;
    let (status, _) = k.run_again(&ALICE, a).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(k.started(), ["Work A"]);
}

#[tokio::test]
async fn running_again_waits_in_the_line() {
    let k = Kanban::new().await;
    k.limits(NONE, Some(1), NONE).await;
    let (b, c) = k.board("X").await;
    let a = k.put(b, c.doing, "A").await;
    k.put(b, c.doing, "B").await;
    k.report("Work", "A", "failure").await;
    k.assert_running(&["Work B"]).await;
    let (status, run) = k.run_again(&ALICE, a).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(run["steps"][0]["status"], "queued");
    // B is in flight: A waits until it's through.
    k.assert_running(&["Work B"]).await;
    k.done("Work", "B").await;
    k.assert_running(&["Push B"]).await;
    k.done("Push", "B").await;
    k.assert_running(&["Work A"]).await;

    // The limit in total holds too: E was never started, and waits for A's session.
    k.limits(Some(1), NONE, NONE).await;
    let e = k.create_as(&VM, b, c.doing, "E").await;
    k.run_again(&ALICE, e).await;
    k.assert_running(&["Work A"]).await;
    k.report("Work", "A", "failure").await;
    k.assert_running(&["Work E"]).await;
}

#[tokio::test]
async fn a_task_whose_automation_never_started_is_started_by_hand() {
    let k = Kanban::new().await;
    let (b, c) = k.board("X").await;
    let a = k.create_as(&VM, b, c.doing, "A").await;
    assert!(k.flag(a).await.is_some());
    let (status, _) = k.run_again(&ALICE, a).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(k.flag(a).await, None);
    k.assert_running(&["Work A"]).await;
    let events = k.events_of(a, "run.started").await;
    assert_eq!(events[0].2["again"], false);
}
