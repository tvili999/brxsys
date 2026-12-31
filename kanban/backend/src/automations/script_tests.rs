//! Script steps (see the module's docs), against a fake scripts package whose runs end as the test
//! says, and a fake agent for the steps after them.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use axum::{
    Router,
    body::{Body, to_bytes},
    extract::Path,
    http::{HeaderMap, Method, Request, StatusCode},
    routing::{get, post},
};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::{AppState, agent::Agent, automations::Automations, events::Events, scripts::Scripts};

/// What the fake scripts package was asked, and its runs.
#[derive(Default)]
struct Fake {
    /// Each start: the script, who it was for, and its body.
    starts: Vec<(String, String, Value)>,
    /// The runs by id, as `GET /runs/{id}` answers; a run left out is gone.
    runs: HashMap<i64, Value>,
    next: i64,
    stops: Vec<i64>,
    /// The agent's sessions started.
    sessions: i64,
}

/// A scripts package (at `/scripts`) and an agent (at `/agent`) on one server: its address.
async fn fake(fake: Arc<Mutex<Fake>>) -> String {
    let (start, run, stop, list, session) =
        (fake.clone(), fake.clone(), fake.clone(), fake.clone(), fake);
    let app = Router::new()
        .route(
            "/scripts/api/scripts",
            get(move || async move {
                let _ = list;
                axum::Json(json!([
                    { "name": "deploy", "description": "Deploys", "timeout_s": 600 },
                    { "name": "broken", "error": "script.yml: no image" },
                ]))
            }),
        )
        .route(
            "/scripts/api/scripts/{name}/runs",
            post(
                move |Path(name): Path<String>, headers: HeaderMap, body: axum::Json<Value>| async move {
                    if name == "absent" {
                        let error = json!({ "error": "there's no script named \"absent\"" });
                        return (StatusCode::NOT_FOUND, axum::Json(error));
                    }
                    let mut fake = start.lock().unwrap();
                    let user = headers["brxsys-for-user"].to_str().unwrap().to_owned();
                    fake.starts.push((name.clone(), user, body.0));
                    fake.next += 1;
                    let id = fake.next;
                    // A script whose script.yml is broken fails as it starts.
                    let status = if name == "broken" { "failed" } else { "queued" };
                    let run = json!({ "id": id, "status": status, "exit_code": null,
                        "error": if name == "broken" { json!("script.yml: no image") } else { json!(null) } });
                    fake.runs.insert(id, run.clone());
                    (StatusCode::CREATED, axum::Json(run))
                },
            ),
        )
        .route(
            "/scripts/api/runs/{id}",
            get(move |Path(id): Path<i64>| async move {
                match run.lock().unwrap().runs.get(&id) {
                    Some(run) => (StatusCode::OK, axum::Json(run.clone())),
                    None => (
                        StatusCode::NOT_FOUND,
                        axum::Json(json!({ "error": format!("there's no run {id}") })),
                    ),
                }
            }),
        )
        .route(
            "/scripts/api/runs/{id}/stop",
            post(move |Path(id): Path<i64>| async move {
                let mut fake = stop.lock().unwrap();
                fake.stops.push(id);
                fake.runs.get_mut(&id).unwrap()["status"] = json!("stopped");
                axum::Json(json!({}))
            }),
        )
        .route(
            "/agent/api/automations/sessions",
            post(move || async move {
                let mut fake = session.lock().unwrap();
                fake.sessions += 1;
                axum::Json(json!({ "id": fake.sessions }))
            }),
        )
        .route(
            "/agent/api/automations/sessions/{id}",
            get(|| async { axum::Json(json!({ "running": true, "waiting": false })) })
                .delete(|| async { axum::Json(json!({})) }),
        )
        .route(
            "/agent/api/automations/sessions/{id}/stop",
            post(|| async { axum::Json(json!({})) }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{address}")
}

struct Kanban {
    app: Router,
    state: AppState,
    fake: Arc<Mutex<Fake>>,
    _dir: tempfile::TempDir,
    board: i64,
    /// Doing (with the pipeline), Done, and Fixed.
    columns: Vec<i64>,
}

impl Kanban {
    async fn new() -> Self {
        let fake_state = Arc::new(Mutex::new(Fake::default()));
        let url = fake(fake_state.clone()).await;
        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::open(&dir.path().join("board.db")).await.unwrap();
        let state = AppState {
            db,
            events: Events::new(),
            files: dir.path().to_path_buf().into(),
            automations: Arc::new(Automations::new(
                Agent::at(&format!("{url}/agent")),
                Scripts::at(&format!("{url}/scripts")),
                "kanban".into(),
            )),
            views: Default::default(),
        };
        let mut kanban = Self {
            app: crate::api::router(state.clone()),
            state,
            fake: fake_state,
            _dir: dir,
            board: 0,
            columns: Vec::new(),
        };
        let board = kanban
            .call(
                Method::POST,
                "/boards",
                json!({ "name": "S", "columns": [
                    { "name": "Doing", "done": false },
                    { "name": "Done", "done": true },
                    { "name": "Other", "done": false },
                ] }),
            )
            .await;
        kanban.board = board["id"].as_i64().unwrap();
        let view = kanban
            .call(
                Method::GET,
                &format!("/boards/{}", kanban.board),
                Value::Null,
            )
            .await;
        kanban.columns = view["columns"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["id"].as_i64().unwrap())
            .collect();
        kanban
    }

    async fn send(&self, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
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
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn call(&self, method: Method, path: &str, body: Value) -> Value {
        let (status, value) = self.send(method, path, body).await;
        assert!(status.is_success(), "{path}: {status} {value}");
        value
    }

    /// Saves Doing's pipeline: start → script (`config`), success → move to Done, failure → the
    /// agent step "Fix".
    async fn pipeline(&self, config: Value) -> Value {
        let link =
            |from: &str, port: &str, to: &str| json!({ "from": from, "port": port, "to": to });
        self.call(
            Method::PUT,
            &format!("/columns/{}/pipeline", self.columns[0]),
            json!({
                "nodes": [
                    { "key": "start", "kind": "start" },
                    { "key": "script", "kind": "script", "config": config },
                    { "key": "done", "kind": "move", "target_column_id": self.columns[1] },
                    { "key": "fix", "kind": "agent", "name": "Fix" },
                ],
                "edges": [
                    link("start", "next", "script"),
                    link("script", "success", "done"),
                    link("script", "failure", "fix"),
                ],
            }),
        )
        .await
    }

    /// A task put in Doing, its run started: its id.
    async fn task(&self, title: &str) -> i64 {
        let task = self
            .call(
                Method::POST,
                "/tasks",
                json!({ "board_id": self.board, "column_id": self.columns[0], "title": title }),
            )
            .await;
        self.state.automations.catch_up(&self.state).await;
        task["id"].as_i64().unwrap()
    }

    async fn run(&self, task: i64) -> Value {
        self.call(Method::GET, &format!("/tasks/{task}/runs"), Value::Null)
            .await[0]
            .clone()
    }

    async fn column(&self, task: i64) -> i64 {
        self.call(Method::GET, &format!("/tasks/{task}"), Value::Null)
            .await["column_id"]
            .as_i64()
            .unwrap()
    }

    /// The fake's run `id` ends so.
    fn end_run(&self, id: i64, status: &str, exit_code: Option<i64>, output: &str) {
        let error = match status {
            "succeeded" => Value::Null,
            "timed_out" => json!("timed out after 5 s"),
            _ => json!(format!("exited with code {}", exit_code.unwrap_or(-1))),
        };
        self.fake.lock().unwrap().runs.insert(
            id,
            json!({ "id": id, "status": status, "exit_code": exit_code, "error": error,
                    "output": output }),
        );
    }

    /// The automations check on the steps, as they do every few seconds.
    async fn check(&self) {
        self.state.automations.check_steps(&self.state).await;
    }

    fn sessions(&self) -> i64 {
        self.fake.lock().unwrap().sessions
    }
}

/// Exit 0 moves the task on; the run is started for the user, from the step, with the
/// placeholders filled in and the step's ids in its env.
#[tokio::test]
async fn a_script_that_exits_0_goes_on_along_success() {
    let k = Kanban::new().await;
    let pipeline = k
        .pipeline(json!({
            "script": "deploy",
            "params": { "msg": "#{task.id} {task.title}", "ids": ["{board.id}/{column.id}", 3],
                        "at": { "run": "{run.id}-{step.id}" } },
            "timeout_s": 120,
        }))
        .await;
    let node = &pipeline["nodes"][1];
    assert_eq!(node["name"], "deploy", "named after its script");
    assert_eq!(node["config"]["icon"], "terminal");

    let task = k.task("Ship it").await;
    let run = k.run(task).await;
    let step = &run["steps"][0];
    assert_eq!(step["kind"], "script");
    assert_eq!(step["status"], "running");
    assert_eq!(step["script_package"], "scripts");
    assert_eq!(step["script_run_id"], 1);
    assert_eq!(step["session_id"], Value::Null);
    let (run_id, step_id) = (run["id"].as_i64().unwrap(), step["id"].as_i64().unwrap());
    {
        let fake = k.fake.lock().unwrap();
        let (script, user, body) = &fake.starts[0];
        assert_eq!(script, "deploy");
        assert_eq!(user, "1");
        assert_eq!(body["source"], "kanban");
        assert_eq!(body["source_ref"], step_id.to_string());
        assert_eq!(body["timeout_s"], 120);
        assert_eq!(
            body["params"],
            json!({
                "msg": format!("#{task} Ship it"),
                "ids": [format!("{}/{}", k.board, k.columns[0]), 3],
                "at": { "run": format!("{run_id}-{step_id}") },
            })
        );
        assert_eq!(
            body["env"],
            json!({
                "KANBAN_TASK_ID": task.to_string(),
                "KANBAN_RUN_ID": run_id.to_string(),
                "KANBAN_STEP_ID": step_id.to_string(),
            })
        );
    }

    // Still running: nothing happens.
    k.check().await;
    assert_eq!(k.run(task).await["steps"][0]["status"], "running");

    k.end_run(1, "succeeded", Some(0), "built\ndeployed\n");
    k.check().await;
    let run = k.run(task).await;
    assert_eq!(run["status"], "succeeded", "{run}");
    let step = &run["steps"][0];
    assert_eq!(step["status"], "succeeded");
    assert_eq!(
        step["summary"],
        "Script run 1 succeeded, exit code 0\n\nOutput:\nbuilt\ndeployed"
    );
    assert_eq!(k.column(task).await, k.columns[1]);
    assert_eq!(k.sessions(), 0);
}

/// Exit 1 goes on along failure, to the agent step; the report has the end of the output.
#[tokio::test]
async fn a_script_that_fails_goes_on_along_failure() {
    let k = Kanban::new().await;
    k.pipeline(json!({ "script": "deploy" })).await;
    let task = k.task("T").await;
    // Default timeout and params.
    assert_eq!(k.fake.lock().unwrap().starts[0].2["params"], json!({}));
    assert!(
        k.fake.lock().unwrap().starts[0]
            .2
            .get("timeout_s")
            .is_none()
    );

    let long = format!("{}\nthe end", "é".repeat(5000));
    k.end_run(1, "failed", Some(1), &long);
    k.check().await;
    let run = k.run(task).await;
    let steps = run["steps"].as_array().unwrap();
    assert_eq!(steps[0]["status"], "failed");
    let summary = steps[0]["summary"].as_str().unwrap();
    assert!(
        summary.starts_with("Script run 1 failed, exit code 1: exited with code 1\n\nOutput:\n…"),
        "{summary}"
    );
    assert!(summary.ends_with("the end"));
    assert!(
        summary.len() < 4_200,
        "about the last 4 KB: {}",
        summary.len()
    );
    assert_eq!(steps[1]["name"], "Fix");
    assert_eq!(steps[1]["status"], "running");
    assert_eq!(k.sessions(), 1);
    assert_eq!(k.column(task).await, k.columns[0]);
}

/// A timeout, a stop and a broken script are failures too; so is one that can't start.
#[tokio::test]
async fn timeouts_broken_and_missing_scripts_fail() {
    let k = Kanban::new().await;
    k.pipeline(json!({ "script": "deploy" })).await;
    let task = k.task("T").await;
    k.end_run(1, "timed_out", Some(137), "");
    k.check().await;
    let run = k.run(task).await;
    assert_eq!(run["steps"][0]["status"], "failed");
    assert_eq!(
        run["steps"][0]["summary"],
        "Script run 1 timed out, exit code 137: timed out after 5 s"
    );
    assert_eq!(run["steps"][1]["name"], "Fix");

    // A broken script fails as it starts: at once, without a check.
    k.pipeline(json!({ "script": "broken" })).await;
    let task = k.task("Broken").await;
    let run = k.run(task).await;
    assert_eq!(run["steps"][0]["status"], "failed", "{run}");
    assert_eq!(
        run["steps"][0]["summary"],
        "Script run 2 failed: script.yml: no image"
    );
    assert_eq!(run["steps"][1]["name"], "Fix");

    // A script that isn't there can't start.
    k.pipeline(json!({ "script": "absent" })).await;
    let task = k.task("Absent").await;
    let run = k.run(task).await;
    assert_eq!(run["steps"][0]["status"], "failed");
    assert_eq!(run["steps"][0]["script_run_id"], Value::Null);
    let summary = run["steps"][0]["summary"].as_str().unwrap();
    assert!(
        summary.starts_with("couldn't start the script “absent”: scripts has no script"),
        "{summary}"
    );
    assert_eq!(run["steps"][1]["name"], "Fix");
}

/// A run the scripts package no longer knows fails its step, and so does one the kanban lost track
/// of by restarting while starting it.
#[tokio::test]
async fn a_lost_run_fails() {
    let k = Kanban::new().await;
    k.pipeline(json!({ "script": "deploy" })).await;
    let task = k.task("T").await;
    k.fake.lock().unwrap().runs.clear();
    k.check().await;
    let run = k.run(task).await;
    assert_eq!(run["steps"][0]["status"], "failed");
    assert_eq!(
        run["steps"][0]["summary"],
        "script run 1 is lost: scripts says it doesn't exist"
    );
    assert_eq!(run["steps"][1]["name"], "Fix");

    let task = k.task("Cut off").await;
    sqlx::query(
        "UPDATE run_steps SET script_run_id = NULL WHERE status = 'running' AND kind = 'script'",
    )
    .execute(&k.state.db)
    .await
    .unwrap();
    k.check().await;
    let run = k.run(task).await;
    assert_eq!(run["steps"][0]["status"], "failed");
    assert!(
        run["steps"][0]["summary"]
            .as_str()
            .unwrap()
            .contains("restarted while starting the script")
    );
}

/// Moving the task out, or stopping the run, stops the script's run.
#[tokio::test]
async fn leaving_or_stopping_stops_the_scripts_run() {
    let k = Kanban::new().await;
    k.pipeline(json!({ "script": "deploy" })).await;
    let task = k.task("T").await;
    k.call(
        Method::POST,
        &format!("/tasks/{task}/move"),
        json!({ "column_id": k.columns[2], "index": 0 }),
    )
    .await;
    k.state.automations.catch_up(&k.state).await;
    let run = k.run(task).await;
    assert_eq!(run["status"], "stopped");
    assert_eq!(run["steps"][0]["status"], "stopped");
    assert_eq!(k.fake.lock().unwrap().stops, [1]);
    // A later check leaves the stopped step alone.
    k.check().await;
    assert_eq!(k.run(task).await["steps"][0]["status"], "stopped");

    let task = k.task("Again").await;
    let run = k.run(task).await;
    k.call(
        Method::POST,
        &format!("/runs/{}/stop", run["id"]),
        Value::Null,
    )
    .await;
    assert_eq!(k.fake.lock().unwrap().stops, [1, 2]);
    assert_eq!(k.run(task).await["steps"][0]["status"], "stopped");
    assert_eq!(k.sessions(), 0);
}

/// Script steps don't wait for the agents' limits, and don't take their room.
#[tokio::test]
async fn scripts_dont_count_against_the_agents_limits() {
    let k = Kanban::new().await;
    k.call(
        Method::PATCH,
        "/settings",
        json!({ "max_agents": 1, "max_agents_per_board": 1 }),
    )
    .await;
    let link = |from: &str, port: &str, to: &str| json!({ "from": from, "port": port, "to": to });
    // The start leads to a script and an agent step at once.
    k.call(
        Method::PUT,
        &format!("/columns/{}/pipeline", k.columns[0]),
        json!({
            "nodes": [
                { "key": "start", "kind": "start" },
                { "key": "script", "kind": "script", "config": { "script": "deploy" } },
                { "key": "work", "kind": "agent", "name": "Work" },
            ],
            "edges": [link("start", "next", "script"), link("start", "next", "work")],
        }),
    )
    .await;
    let first = k.task("First").await;
    let run = k.run(first).await;
    let status: Vec<&str> = run["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| step["status"].as_str().unwrap())
        .collect();
    assert_eq!(status, ["running", "running"], "{run}");
    // The agent's one slot is taken, but another task's script starts anyway.
    let second = k.task("Second").await;
    let run = k.run(second).await;
    let steps = run["steps"].as_array().unwrap();
    let script = steps.iter().find(|step| step["kind"] == "script").unwrap();
    let agent = steps.iter().find(|step| step["kind"] == "agent").unwrap();
    assert_eq!(script["status"], "running");
    assert_eq!(agent["status"], "queued");
    assert_eq!(k.sessions(), 1);
}

/// A script node needs a script, an object of params and a timeout in range; loops need an agent.
#[tokio::test]
async fn script_nodes_are_checked() {
    let k = Kanban::new().await;
    let path = format!("/columns/{}/pipeline", k.columns[0]);
    let save = |nodes: Value, edges: Value| {
        let path = path.clone();
        let k = &k;
        async move {
            k.send(
                Method::PUT,
                &path,
                json!({ "nodes": nodes, "edges": edges }),
            )
            .await
        }
    };
    let one = |config: Value| {
        json!([
            { "key": "start", "kind": "start" },
            { "key": "s", "kind": "script", "config": config },
        ])
    };
    for (config, says) in [
        (json!({}), "pick a script"),
        (json!({ "script": " " }), "pick a script"),
        (json!({ "script": "x".repeat(65) }), "pick a script"),
        (
            json!({ "script": "a", "params": [1] }),
            "params must be a JSON object",
        ),
        (
            json!({ "script": "a", "params": "x" }),
            "params must be a JSON object",
        ),
        (
            json!({ "script": "a", "timeout_s": 0 }),
            "timeout must be from 1 to 3600",
        ),
        (
            json!({ "script": "a", "timeout_s": 3601 }),
            "timeout must be from 1 to 3600",
        ),
        (
            json!({ "script": "a", "timeout_s": "5" }),
            "timeout must be from 1 to 3600",
        ),
    ] {
        let (status, body) = save(one(config.clone()), json!([])).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{config}: {body}");
        assert!(
            body["error"].as_str().unwrap().contains(says),
            "{config}: {body}"
        );
    }
    let (status, body) = save(
        one(json!({ "script": "deploy", "params": null, "timeout_s": null, "color": "rose" })),
        json!([{ "from": "start", "port": "next", "to": "s" }]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["nodes"][1]["config"],
        json!({ "script": "deploy", "params": {}, "timeout_s": null, "color": "rose",
                "icon": "terminal" })
    );

    // script → join → script → back to the join: a loop with no agent step is refused.
    let link = |from: &str, port: &str, to: &str| json!({ "from": from, "port": port, "to": to });
    let nodes = |second: &str| {
        json!([
            { "key": "start", "kind": "start" },
            { "key": "a", "kind": "script", "config": { "script": "a" } },
            { "key": "j", "kind": "join", "config": { "mode": "any" } },
            { "key": "b", "kind": second, "name": "B", "config": { "script": "b" } },
        ])
    };
    let edges = json!([
        link("start", "next", "a"),
        link("a", "success", "j"),
        link("j", "next", "b"),
        link("b", "failure", "j"),
    ]);
    let (status, body) = save(nodes("script"), edges.clone()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["error"].as_str().unwrap().contains("no agent step"),
        "{body}"
    );
    let (status, body) = save(nodes("agent"), edges).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

/// The editor's picker gets the scripts package's list, and the placeholders.
#[tokio::test]
async fn the_editor_lists_the_scripts() {
    let k = Kanban::new().await;
    let list = k.call(Method::GET, "/scripts", Value::Null).await;
    assert_eq!(list["package"], "scripts");
    assert_eq!(list["available"], true);
    assert_eq!(list["scripts"][0]["name"], "deploy");
    assert_eq!(list["scripts"][0]["timeout_s"], 600);
    assert_eq!(list["scripts"][1]["error"], "script.yml: no image");
    assert_eq!(list["placeholders"][0], "{task.id}");
}

#[tokio::test]
async fn a_run_keeps_the_pipeline_it_started_with() {
    let k = Kanban::new().await;
    let saved = k.pipeline(json!({ "script": "deploy" })).await;
    let run = k.run(k.task("Ship it").await).await;
    assert!(run.get("pipeline").is_none(), "not in the task's list");
    let path = format!("/runs/{}", run["id"]);

    // Edited, and the column it moves to deleted.
    let edited = json!({ "nodes": [{ "key": "start", "kind": "start" }] });
    let column = format!("/columns/{}", k.columns[0]);
    k.call(Method::PUT, &format!("{column}/pipeline"), edited)
        .await;
    let target = format!("/columns/{}", k.columns[1]);
    k.call(Method::DELETE, &target, Value::Null).await;

    let one = k.call(Method::GET, &path, Value::Null).await;
    assert_eq!(one["steps"], run["steps"]);
    let pipeline = &one["pipeline"];
    assert_eq!(pipeline["edges"], saved["edges"]);
    assert_eq!(pipeline["nodes"][1], saved["nodes"][1]);
    assert_eq!(pipeline["nodes"][2]["target_column_id"], k.columns[1]);
    assert_eq!(pipeline["nodes"][2]["target_column_name"], "Done");

    // Runs from before the copy had the columns' names.
    sqlx::query("UPDATE runs SET pipeline = json_remove(pipeline, '$.nodes[2].target_column_name')")
        .execute(&k.state.db)
        .await
        .unwrap();
    assert_eq!(k.call(Method::GET, &path, Value::Null).await, one);
}
