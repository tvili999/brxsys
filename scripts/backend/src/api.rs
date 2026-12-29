//! The HTTP API under `/api`. Everything but `/health` needs a signed-in user or a package.

use axum::{Json, Router, routing::get};
use serde::Serialize;

use crate::{AppState, files, runs, schedules};

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .merge(runs::router())
        .merge(files::router())
        .merge(schedules::router())
        .with_state(state)
}

#[derive(Serialize)]
struct Health {
    status: &'static str,
    version: &'static str,
}

async fn health() -> Json<Health> {
    Json(Health {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
    })
}

#[cfg(test)]
mod tests {
    use std::{path::PathBuf, sync::Arc, sync::atomic::Ordering, time::Duration};

    use axum::{
        body::{Body, to_bytes},
        http::{Method, Request, StatusCode},
    };
    use serde_json::{Value, json};
    use tower::ServiceExt;

    use crate::{
        AppState,
        engine::{MAX_OUTPUT, fake::Fake},
        runner::{self, Config, Runner, Source, Start},
        schedules::Scheduler,
    };

    struct Api {
        app: axum::Router,
        /// The whole app, with what's at its root beside `/api`.
        root: axum::Router,
        runner: Arc<Runner>,
        scheduler: Arc<Scheduler>,
        fake: Arc<Fake>,
        scripts: PathBuf,
        _dir: tempfile::TempDir,
    }

    impl Api {
        async fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let db = crate::db::open(&dir.path().join("scripts.db"))
                .await
                .unwrap();
            let scripts = dir.path().join("scripts");
            std::fs::create_dir(&scripts).unwrap();
            let fake = Arc::new(Fake::default());
            let runner = Arc::new(Runner::new(
                db,
                fake.clone(),
                Config {
                    scripts_dir: scripts.clone(),
                    container_scripts_dir: "/shared/scripts".into(),
                    brx_url: "http://brxsys-system:8080".into(),
                    brx_api_key: "bxp_key".into(),
                },
            ));
            let scheduler = Arc::new(Scheduler::new(runner.clone()));
            let state = AppState {
                runner: runner.clone(),
                scheduler: scheduler.clone(),
            };
            Self {
                app: super::router(state.clone()),
                root: crate::app(state, None),
                runner,
                scheduler,
                fake,
                scripts,
                _dir: dir,
            }
        }

        /// Writes the script `name` with this `script.yml`.
        fn script(&self, name: &str, yml: &str) {
            let dir = self.scripts.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("script.yml"), yml).unwrap();
        }

        async fn send(
            &self,
            method: Method,
            path: &str,
            body: Option<Value>,
            user: bool,
        ) -> (StatusCode, Value) {
            let mut request = Request::builder().method(method).uri(path);
            if user {
                request = request
                    .header("x-brxsys-user", "1")
                    .header("x-brxsys-username", "admin");
            }
            let request = match body {
                Some(body) => request
                    .header("content-type", "application/json")
                    .body(Body::from(body.to_string())),
                None => request.body(Body::empty()),
            }
            .unwrap();
            let response = self.app.clone().oneshot(request).await.unwrap();
            let status = response.status();
            let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
            let value = serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()));
            (status, value)
        }

        async fn call(
            &self,
            method: Method,
            path: &str,
            body: Option<Value>,
        ) -> (StatusCode, Value) {
            self.send(method, path, body, true).await
        }

        /// Starts a run of `name` and waits for its end.
        async fn run(&self, name: &str, params: Value) -> Value {
            let (status, run) = self
                .call(
                    Method::POST,
                    &format!("/scripts/{name}/runs"),
                    Some(json!({"params": params, "wait_s": 30})),
                )
                .await;
            assert_eq!(status, StatusCode::CREATED, "{run}");
            run
        }

        async fn get(&self, id: &Value) -> Value {
            let (status, run) = self.call(Method::GET, &format!("/runs/{id}"), None).await;
            assert_eq!(status, StatusCode::OK, "{run}");
            run
        }

        /// Polls the run until `done` holds for it.
        async fn until(&self, id: &Value, done: impl Fn(&Value) -> bool) -> Value {
            for _ in 0..200 {
                let run = self.get(id).await;
                if done(&run) {
                    return run;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            panic!("the run never got there: {}", self.get(id).await);
        }
    }

    fn lines(run: &Value) -> Vec<&str> {
        run["output"].as_str().unwrap().lines().collect()
    }

    #[tokio::test]
    async fn needs_a_user_or_a_package() {
        let api = Api::new().await;
        let (status, _) = api.send(Method::GET, "/scripts", None, false).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let (status, _) = api.send(Method::GET, "/health", None, false).await;
        assert_eq!(status, StatusCode::OK);
    }

    #[tokio::test]
    async fn scripts_are_listed_with_their_errors() {
        let api = Api::new().await;
        api.script(
            "hello",
            "description: Says hello\nimage: alpine\ncommand: echo hello\nparameters: {type: object}\n",
        );
        api.script(
            "built",
            "build: Dockerfile\ncommand: [./run]\ntimeout_s: 10\n",
        );
        std::fs::write(api.scripts.join("built/Dockerfile"), "FROM alpine\n").unwrap();
        api.script("broken", "image: alpine\n");

        let (status, scripts) = api.call(Method::GET, "/scripts", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            scripts,
            json!([
                {"name": "broken", "error": "`command` is required"},
                {"name": "built", "build": "Dockerfile", "command": ["./run"], "timeout_s": 10},
                {
                    "name": "hello",
                    "description": "Says hello",
                    "image": "alpine",
                    "command": "echo hello",
                    "parameters": {"type": "object"},
                    "timeout_s": 300,
                },
            ])
        );
    }

    #[tokio::test]
    async fn a_run_gets_its_params_and_env() {
        let api = Api::new().await;
        api.script(
            "show",
            r#"
image: python:3.12-slim
command: ["env:BRX_URL env:BRX_API_KEY env:BRX_USER_ID env:BRX_USERNAME env:SCRIPT_NAME", "env:SCRIPT_RUN_ID env:SCRIPT_PARAMS env:LOG_LEVEL env:HOME stdin"]
env: {LOG_LEVEL: debug, BRX_URL: "http://elsewhere"}
parameters:
  type: object
  properties: {task_id: {type: integer}}
  required: [task_id]
"#,
        );
        let run = api.run("show", json!({"task_id": 7})).await;
        assert_eq!(run["status"], "succeeded", "{run}");
        assert_eq!(run["exit_code"], 0);
        assert_eq!(run["error"], Value::Null);
        let id = run["id"].as_i64().unwrap();
        assert_eq!(
            lines(&run),
            [
                "BRX_URL=http://brxsys-system:8080",
                "BRX_API_KEY=bxp_key",
                "BRX_USER_ID=1",
                "BRX_USERNAME=admin",
                "SCRIPT_NAME=show",
                &format!("SCRIPT_RUN_ID={id}"),
                r#"SCRIPT_PARAMS={"task_id":7}"#,
                "LOG_LEVEL=debug",
                "HOME=/tmp",
                r#"{"task_id":7}"#,
            ]
        );
        assert_eq!(run["params"], json!({"task_id": 7}));
        assert_eq!(run["script"], "show");
        assert_eq!(run["user_id"], 1);
        assert_eq!(run["username"], "admin");
        assert_eq!(run["source"], "api");
        assert_eq!(run["output_truncated"], false);
        for time in ["created_at", "started_at", "ended_at"] {
            assert!(run[time].is_string(), "{time}: {run}");
        }
    }

    #[tokio::test]
    async fn a_package_can_start_runs_as_itself() {
        let api = Api::new().await;
        api.script(
            "who",
            "image: alpine\ncommand: [env:BRX_USER_ID env:BRX_USERNAME]\n",
        );
        let request = Request::builder()
            .method(Method::POST)
            .uri("/scripts/who/runs")
            .header("x-brxsys-source-pkg", "environment-incus")
            .header("content-type", "application/json")
            .body(Body::from(r#"{"wait_s": 10}"#))
            .unwrap();
        let response = api.app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let run: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(lines(&run), ["BRX_USER_ID=", "BRX_USERNAME=environment-incus"]);
        assert_eq!(run["user_id"], Value::Null);
        assert_eq!(run["params"], json!({}));
    }

    #[tokio::test]
    async fn the_internal_start_takes_a_source_and_extra_env() {
        let api = Api::new().await;
        api.script(
            "step",
            "image: alpine\ncommand: [env:EXTRA env:BRX_URL env:BRX_USERNAME]\n",
        );
        let id = api
            .runner
            .start(Start {
                script: "step".into(),
                params: json!({}),
                user_id: Some(3),
                username: "eve".into(),
                source: Source::Kanban,
                source_ref: Some("step 12".into()),
                env: vec![
                    ("EXTRA".into(), "yes".into()),
                    ("BRX_URL".into(), "http://elsewhere".into()),
                ],
                timeout_s: None,
            })
            .await
            .unwrap();
        let run = api
            .until(&json!(id), |run| run["status"] == "succeeded")
            .await;
        assert_eq!(
            lines(&run),
            [
                "EXTRA=yes",
                "BRX_URL=http://brxsys-system:8080",
                "BRX_USERNAME=eve"
            ]
        );
        assert_eq!(run["source"], "kanban");
        assert_eq!(run["source_ref"], "step 12");
        assert_eq!(run["user_id"], 3);
    }

    #[tokio::test]
    async fn the_api_takes_a_source_kanban_env_and_a_timeout() {
        let api = Api::new().await;
        api.script(
            "step",
            "image: alpine\ncommand: [env:KANBAN_TASK_ID env:KANBAN_STEP_ID sleep:5000]\ntimeout_s: 600\n",
        );
        let (status, run) = api
            .call(
                Method::POST,
                "/scripts/step/runs",
                Some(json!({
                    "source": "kanban",
                    "source_ref": "12",
                    "env": {"KANBAN_TASK_ID": "7", "KANBAN_STEP_ID": "12"},
                    "timeout_s": 1,
                    "wait_s": 30,
                })),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{run}");
        assert_eq!(run["status"], "timed_out");
        assert_eq!(run["error"], "timed out after 1 s");
        assert_eq!(lines(&run), ["KANBAN_TASK_ID=7", "KANBAN_STEP_ID=12"]);
        assert_eq!(run["source"], "kanban");
        assert_eq!(run["source_ref"], "12");

        // Without them it's a start by hand, with the script's own timeout.
        api.script("plain", "image: alpine\ncommand: [print:hi]\n");
        let run = api.run("plain", json!({})).await;
        assert_eq!(run["source"], "api");
        assert_eq!(run["source_ref"], Value::Null);

        let start = |body: Value| api.call(Method::POST, "/scripts/plain/runs", Some(body));
        for (body, says) in [
            (json!({"source": "tool"}), "source must be"),
            (json!({"source_ref": "a\nb"}), "source_ref must be"),
            (json!({"env": {"BRX_URL": "x"}}), "only KANBAN_*"),
            (json!({"env": {"KANBAN_1-X": "x"}}), "only KANBAN_*"),
            (
                json!({"env": {"KANBAN_X": "x".repeat(5000)}}),
                "at most 4096",
            ),
            (json!({"timeout_s": 0}), "timeout_s must be 1 to 3600"),
            (json!({"timeout_s": 3601}), "timeout_s must be 1 to 3600"),
        ] {
            let (status, answer) = start(body.clone()).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{body}: {answer}");
            assert!(
                answer["error"].as_str().unwrap().contains(says),
                "{body}: {answer}"
            );
        }
        let (status, _) = start(json!({"env": {"KANBAN_X": 1}})).await;
        assert!(status.is_client_error());
    }

    #[tokio::test]
    async fn exit_codes_and_failures_to_start_are_kept() {
        let api = Api::new().await;
        api.script("three", "image: alpine\ncommand: [print:bye exit:3]\n");
        let run = api.run("three", json!({})).await;
        assert_eq!(run["status"], "failed");
        assert_eq!(run["exit_code"], 3);
        assert_eq!(run["error"], "exited with code 3");
        assert_eq!(lines(&run), ["bye"]);

        api.script("nowhere", "image: missing\ncommand: [print:hi]\n");
        let run = api.run("nowhere", json!({})).await;
        assert_eq!(run["status"], "failed");
        assert_eq!(run["exit_code"], Value::Null);
        assert_eq!(run["error"], "couldn't pull missing: pull access denied");
        assert_eq!(lines(&run), ["pull access denied for missing"]);

        api.script("unbuildable", "build: Dockerfile\ncommand: [print:hi]\n");
        std::fs::write(api.scripts.join("unbuildable/Dockerfile"), "RUN FAIL\n").unwrap();
        let run = api.run("unbuildable", json!({})).await;
        assert_eq!(run["status"], "failed");
        assert_eq!(run["error"], "the build failed");
        assert_eq!(
            lines(&run),
            ["Step 1/1", "The command returned a non-zero code: 1"]
        );

        std::fs::write(api.scripts.join("unbuildable/Dockerfile"), "FROM alpine\n").unwrap();
        let run = api.run("unbuildable", json!({})).await;
        assert_eq!(run["status"], "succeeded");
        assert_eq!(lines(&run), ["Step 1/1", "hi"]);
        assert_eq!(api.fake.builds.load(Ordering::SeqCst), 2);

        // A broken script.yml is a run that failed at once, saying why.
        api.script("broken", "image: alpine\ncommand: [x]\ntimeout_s: 0\n");
        let run = api.run("broken", json!({})).await;
        assert_eq!(run["status"], "failed");
        assert_eq!(run["error"], "script.yml: `timeout_s` must be 1 to 3600");
        assert_eq!(run["started_at"], Value::Null);
        assert!(run["ended_at"].is_string());
    }

    #[tokio::test]
    async fn bad_starts_are_refused() {
        let api = Api::new().await;
        api.script(
            "typed",
            "image: alpine\ncommand: x\nparameters: {type: object, properties: {n: {type: integer}}, required: [n]}\n",
        );
        let start = |name: &str, body: Value| {
            let path = format!("/scripts/{name}/runs");
            let api = &api;
            async move { api.call(Method::POST, &path, Some(body)).await }
        };

        let (status, body) = start("typed", json!({"params": {"n": "two"}})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert!(body["error"].as_str().unwrap().contains("/n"), "{body}");
        let (status, body) = start("typed", json!({})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(body["error"].as_str().unwrap().contains("\"n\""), "{body}");
        let (status, _) = start("typed", json!({"params": [1]})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let (status, _) = start("typed", json!({"params": {"n": 1}, "wait_s": 61})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let (status, _) = start("typed", json!({"params": {"n": 1}, "unknown": 1})).await;
        assert!(status.is_client_error());
        // Too big for SCRIPT_PARAMS, though under the body limit.
        let big = "x".repeat(crate::runner::MAX_PARAMS);
        let (status, body) = start("typed", json!({"params": {"n": 1, "s": big}})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(
            body["error"].as_str().unwrap().contains("over the limit"),
            "{body}"
        );

        let (status, body) = start("absent", json!({})).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["error"], "there's no script named \"absent\"");
        let (status, _) = start("..", json!({})).await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        // None of these made a run.
        let (_, runs) = api.call(Method::GET, "/runs", None).await;
        assert_eq!(runs, json!([]));
        let (status, _) = api.call(Method::GET, "/runs/99", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn runs_time_out() {
        let api = Api::new().await;
        api.script(
            "slow",
            "image: alpine\ncommand: [print:started sleep:5000 print:never]\ntimeout_s: 1\n",
        );
        let run = api.run("slow", json!({})).await;
        assert_eq!(run["status"], "timed_out");
        assert_eq!(run["error"], "timed out after 1 s");
        assert_eq!(run["exit_code"], 137);
        assert_eq!(lines(&run), ["started"]);
    }

    #[tokio::test]
    async fn runs_can_be_stopped_while_running_or_queued() {
        let api = Api::new().await;
        api.script(
            "long",
            "image: alpine\ncommand: [print:first sleep:10000]\n",
        );
        let (_, run) = api
            .call(Method::POST, "/scripts/long/runs", Some(json!({})))
            .await;
        // It may have started already: the runner picks it up at once.
        assert!(
            run["status"] == "queued" || run["status"] == "running",
            "{run}"
        );
        let id = run["id"].clone();
        // The output shows while it runs. The run is read before its live output, so the first
        // output can come with the status it had just before: wait for both.
        api.until(&id, |run| {
            run["output"] == "first\n" && run["status"] == "running"
        })
        .await;

        let (status, run) = api
            .call(Method::POST, &format!("/runs/{id}/stop"), None)
            .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(run["status"], "stopped");
        assert_eq!(run["error"], "stopped by admin");
        assert_eq!(lines(&run), ["first"]);
        let (status, body) = api
            .call(Method::POST, &format!("/runs/{id}/stop"), None)
            .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body["error"], "the run has already ended: stopped");
        let (status, _) = api.call(Method::POST, "/runs/99/stop", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        // Four fill the slots; the fifth waits, and is stopped before it starts.
        let mut ids = Vec::new();
        for _ in 0..5 {
            let (_, run) = api
                .call(Method::POST, "/scripts/long/runs", Some(json!({})))
                .await;
            ids.push(run["id"].clone());
        }
        for id in &ids[..4] {
            api.until(id, |run| run["status"] == "running").await;
        }
        assert_eq!(api.get(&ids[4]).await["status"], "queued");
        let (_, run) = api
            .call(Method::POST, &format!("/runs/{}/stop", ids[4]), None)
            .await;
        assert_eq!(run["status"], "stopped");
        assert_eq!(run["started_at"], Value::Null);
        for id in &ids[..4] {
            let (_, run) = api
                .call(Method::POST, &format!("/runs/{id}/stop"), None)
                .await;
            assert_eq!(run["status"], "stopped");
        }
        assert_eq!(api.fake.most_running.load(Ordering::SeqCst), 4);
    }

    #[tokio::test]
    async fn at_most_four_run_at_once() {
        let api = Api::new().await;
        api.script("short", "image: alpine\ncommand: [sleep:200 print:done]\n");
        let mut ids = Vec::new();
        for _ in 0..7 {
            let (_, run) = api
                .call(Method::POST, "/scripts/short/runs", Some(json!({})))
                .await;
            ids.push(run["id"].clone());
        }
        for id in &ids {
            let run = api.until(id, |run| run["status"] == "succeeded").await;
            assert_eq!(lines(&run), ["done"]);
        }
        assert_eq!(api.fake.most_running.load(Ordering::SeqCst), 4);
    }

    #[tokio::test]
    async fn only_the_last_megabyte_of_output_is_kept() {
        let api = Api::new().await;
        api.script(
            "loud",
            "image: alpine\ncommand: [print:start bytes:1500000 print:end]\n",
        );
        let run = api.run("loud", json!({})).await;
        assert_eq!(run["status"], "succeeded");
        let output = run["output"].as_str().unwrap();
        assert_eq!(output.len(), MAX_OUTPUT);
        assert!(output.ends_with("xxend\n"));
        assert_eq!(run["output_truncated"], true);
    }

    #[tokio::test]
    async fn runs_are_listed_newest_first() {
        let api = Api::new().await;
        api.script("a", "image: alpine\ncommand: [print:a]\n");
        api.script("b", "image: alpine\ncommand: [print:b]\n");
        let mut ids = Vec::new();
        for name in ["a", "b", "a", "a"] {
            ids.push(api.run(name, json!({})).await["id"].as_i64().unwrap());
        }
        let (_, runs) = api.call(Method::GET, "/runs", None).await;
        let listed: Vec<_> = runs
            .as_array()
            .unwrap()
            .iter()
            .map(|run| run["id"].as_i64().unwrap())
            .collect();
        assert_eq!(listed, [ids[3], ids[2], ids[1], ids[0]]);
        assert!(runs[0].get("output").is_none());

        let (_, runs) = api.call(Method::GET, "/runs?script=a&limit=2", None).await;
        let listed: Vec<_> = runs
            .as_array()
            .unwrap()
            .iter()
            .map(|run| run["id"].as_i64().unwrap())
            .collect();
        assert_eq!(listed, [ids[3], ids[2]]);
        let (status, _) = api.call(Method::GET, "/runs?limit=0", None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn a_restart_fails_the_runs_it_cut_off() {
        let api = Api::new().await;
        let db = api.runner.db();
        sqlx::query(
            "INSERT INTO runs (script, status, username, source, started_at)
             VALUES ('x', 'running', 'admin', 'api', '2026-11-01T00:00:00.000Z'),
                    ('x', 'queued', 'admin', 'api', NULL),
                    ('x', 'succeeded', 'admin', 'api', '2026-11-01T00:00:00.000Z')",
        )
        .execute(db)
        .await
        .unwrap();
        api.runner.recover().await.unwrap();
        assert_eq!(api.fake.cleaned_up.load(Ordering::SeqCst), 1);
        for (id, status, error) in [
            (1, "failed", json!("package restarted")),
            (2, "failed", json!("package restarted")),
            (3, "succeeded", Value::Null),
        ] {
            let run = api.get(&json!(id)).await;
            assert_eq!((&run["status"], &run["error"]), (&json!(status), &error));
            if status == "failed" {
                assert!(run["ended_at"].is_string());
            }
        }
    }

    #[tokio::test]
    async fn old_runs_are_pruned_but_each_script_keeps_its_last_fifty() {
        let api = Api::new().await;
        let db = api.runner.db();
        let insert = |script: &'static str, status: &'static str, age_days: i64| {
            sqlx::query(
                "INSERT INTO runs (script, status, username, source, created_at)
                 VALUES (?, ?, 'admin', 'api', strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?))",
            )
            .bind(script)
            .bind(status)
            .bind(format!("-{age_days} days"))
            .execute(db)
        };
        // a: 55 old runs and a new one: the 6 oldest go. b: 3 old runs, all kept. c: a run
        // still going on, however old.
        for _ in 0..55 {
            insert("a", "succeeded", 40).await.unwrap();
        }
        insert("a", "failed", 1).await.unwrap();
        for _ in 0..3 {
            insert("b", "failed", 90).await.unwrap();
        }
        insert("c", "running", 60).await.unwrap();

        assert_eq!(runner::prune(db).await.unwrap(), 6);
        let count = |script: &'static str| {
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM runs WHERE script = ?")
                .bind(script)
                .fetch_one(db)
        };
        assert_eq!(count("a").await.unwrap(), 50);
        assert_eq!(count("b").await.unwrap(), 3);
        assert_eq!(count("c").await.unwrap(), 1);
        let oldest: i64 = sqlx::query_scalar("SELECT MIN(id) FROM runs WHERE script = 'a'")
            .fetch_one(db)
            .await
            .unwrap();
        assert_eq!(oldest, 7);
        assert_eq!(runner::prune(db).await.unwrap(), 0);
    }

    fn at(time: &str) -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::parse_from_rfc3339(time).unwrap().to_utc()
    }

    impl Api {
        /// Makes a schedule, which must work.
        async fn schedule(&self, body: Value) -> Value {
            let (status, schedule) = self.call(Method::POST, "/schedules", Some(body)).await;
            assert_eq!(status, StatusCode::CREATED, "{schedule}");
            schedule
        }

        /// The runs, oldest first.
        async fn runs(&self) -> Vec<Value> {
            let (_, runs) = self.call(Method::GET, "/runs", None).await;
            let mut runs = runs.as_array().unwrap().clone();
            runs.reverse();
            runs
        }
    }

    #[tokio::test]
    async fn scripts_are_listed_with_their_last_run_and_next_scheduled_time() {
        let api = Api::new().await;
        api.script("hello", "image: alpine\ncommand: [print:hi]\n");
        api.script("idle", "image: alpine\ncommand: [print:hi]\n");
        api.run("hello", json!({})).await;
        let second = api.run("hello", json!({})).await;
        api.schedule(json!({"script": "hello", "cron": "0 3 * * *"}))
            .await;
        api.schedule(json!({"script": "hello", "cron": "* * * * *"}))
            .await;
        api.schedule(json!({"script": "idle", "cron": "* * * * *", "enabled": false}))
            .await;
        // The script.yml broke after it ran: the run is still shown.
        api.script("hello", "image: alpine\n");

        let (status, scripts) = api.call(Method::GET, "/scripts", None).await;
        assert_eq!(status, StatusCode::OK);
        let hello = &scripts[0];
        assert_eq!(hello["error"], "`command` is required");
        assert_eq!(hello["last_run"]["id"], second["id"]);
        assert_eq!(hello["last_run"]["status"], "succeeded");
        // The earliest of its schedules: the next minute.
        let next = at(hello["next_run_at"].as_str().unwrap());
        let now = chrono::Utc::now();
        assert!(
            next > now && next - now <= chrono::TimeDelta::minutes(1),
            "{next}"
        );
        let idle = &scripts[1];
        assert_eq!(idle["name"], "idle");
        assert_eq!(idle.get("last_run"), None);
        assert_eq!(idle.get("next_run_at"), None);
    }

    #[tokio::test]
    async fn a_scripts_files_can_be_listed_and_read() {
        let api = Api::new().await;
        api.script("hello", "image: alpine\ncommand: [print:hi]\n");
        std::fs::create_dir(api.scripts.join("hello/lib")).unwrap();
        std::fs::write(api.scripts.join("hello/lib/main.py"), "print('hi')\n").unwrap();
        std::fs::write(api.scripts.join("secret"), "s").unwrap();
        std::os::unix::fs::symlink(api.scripts.join("secret"), api.scripts.join("hello/link"))
            .unwrap();
        std::os::unix::fs::symlink(api.scripts.join("hello"), api.scripts.join("alias")).unwrap();

        let (status, listing) = api.call(Method::GET, "/scripts/hello/files", None).await;
        assert_eq!(status, StatusCode::OK, "{listing}");
        assert_eq!(
            listing,
            json!({"files": [
                {"path": "lib/main.py", "size": 12},
                {"path": "script.yml", "size": 34},
            ], "truncated": false})
        );

        let (status, file) = api
            .call(Method::GET, "/scripts/hello/files/lib/main.py", None)
            .await;
        assert_eq!(status, StatusCode::OK, "{file}");
        assert_eq!(
            file,
            json!({"path": "lib/main.py", "size": 12, "content": "print('hi')\n",
                   "truncated": false, "binary": false})
        );

        for (path, expected) in [
            ("/scripts/hello/files/link", StatusCode::NOT_FOUND),
            ("/scripts/hello/files/nope.py", StatusCode::NOT_FOUND),
            ("/scripts/hello/files/lib", StatusCode::NOT_FOUND),
            (
                "/scripts/hello/files/lib/%2E%2E/%2E%2E/secret",
                StatusCode::BAD_REQUEST,
            ),
            ("/scripts/alias/files", StatusCode::NOT_FOUND),
            ("/scripts/alias/files/script.yml", StatusCode::NOT_FOUND),
            ("/scripts/absent/files", StatusCode::NOT_FOUND),
            ("/scripts/../files", StatusCode::NOT_FOUND),
        ] {
            let (status, body) = api.call(Method::GET, path, None).await;
            assert_eq!(status, expected, "{path}: {body}");
        }
        let (status, _) = api
            .send(Method::GET, "/scripts/hello/files", None, false)
            .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn schedules_can_be_made_changed_and_deleted() {
        let api = Api::new().await;
        api.script(
            "typed",
            "image: alpine\ncommand: x\nparameters: {type: object, properties: {n: {type: integer}}}\n",
        );
        api.script("other", "image: alpine\ncommand: x\n");

        let schedule = api
            .schedule(json!({"script": "typed", "cron": " */15 * * * * ", "params": {"n": 1}, "note": "quarterly"}))
            .await;
        let id = schedule["id"].clone();
        assert_eq!(schedule["script"], "typed");
        assert_eq!(schedule["cron"], "*/15 * * * *");
        assert_eq!(schedule["timezone"], "UTC");
        assert_eq!(schedule["params"], json!({"n": 1}));
        assert_eq!(schedule["enabled"], true);
        assert_eq!(schedule["note"], "quarterly");
        assert_eq!(schedule["user_id"], 1);
        assert_eq!(schedule["username"], "admin");
        assert_eq!(schedule["last_run"], Value::Null);
        assert_eq!(schedule["last_skipped_at"], Value::Null);
        // The next quarter hour from now.
        let next = at(schedule["next_run_at"].as_str().unwrap());
        let now = chrono::Utc::now();
        assert!(
            next > now && next - now <= chrono::TimeDelta::minutes(15),
            "{next}"
        );
        assert_eq!(chrono::Timelike::minute(&next) % 15, 0);

        let (status, listed) = api.call(Method::GET, "/schedules", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(listed.as_array().unwrap().len(), 1);
        assert_eq!(listed[0]["id"], id);

        // Disabled: no next time.
        let path = format!("/schedules/{id}");
        let (status, changed) = api
            .call(Method::PATCH, &path, Some(json!({"enabled": false})))
            .await;
        assert_eq!(status, StatusCode::OK, "{changed}");
        assert_eq!(changed["enabled"], false);
        assert_eq!(changed["next_run_at"], Value::Null);
        assert_eq!(changed["note"], "quarterly");

        let (_, changed) = api
            .call(
                Method::PATCH,
                &path,
                Some(
                    json!({"cron": "0 9 * * *", "timezone": "Europe/Budapest", "script": "other",
                            "params": {}, "note": "", "enabled": true}),
                ),
            )
            .await;
        assert_eq!(changed["cron"], "0 9 * * *");
        assert_eq!(changed["timezone"], "Europe/Budapest");
        assert_eq!(changed["script"], "other");
        assert_eq!(changed["params"], json!({}));
        assert_eq!(changed["note"], "");
        assert!(changed["next_run_at"].is_string());
        // A change by someone else doesn't change whose it is.
        let request = Request::builder()
            .method(Method::PATCH)
            .uri(&path)
            .header("x-brxsys-user", "2")
            .header("x-brxsys-username", "eve")
            .header("content-type", "application/json")
            .body(Body::from(r#"{"note": "eve was here"}"#))
            .unwrap();
        assert_eq!(
            api.app.clone().oneshot(request).await.unwrap().status(),
            StatusCode::OK
        );
        let (_, got) = api.call(Method::GET, &path, None).await;
        assert_eq!(
            (&got["note"], &got["username"]),
            (&json!("eve was here"), &json!("admin"))
        );

        let (status, _) = api.call(Method::DELETE, &path, None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (status, _) = api.call(Method::DELETE, &path, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = api.call(Method::GET, &path, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = api
            .call(Method::PATCH, &path, Some(json!({"enabled": true})))
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (_, listed) = api.call(Method::GET, "/schedules", None).await;
        assert_eq!(listed, json!([]));
        let (status, _) = api.send(Method::GET, "/schedules", None, false).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn bad_schedules_are_refused_with_the_reason() {
        let api = Api::new().await;
        api.script(
            "typed",
            "image: alpine\ncommand: x\nparameters: {type: object, properties: {n: {type: integer}}, required: [n]}\n",
        );
        api.script("broken", "image: alpine\n");
        let refused = |body: Value| {
            let api = &api;
            async move {
                let (status, body) = api.call(Method::POST, "/schedules", Some(body)).await;
                assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
                body["error"].as_str().unwrap().to_owned()
            }
        };
        let ok = json!({"script": "typed", "cron": "* * * * *", "params": {"n": 1}});
        let with = |key: &str, value: Value| {
            let mut body = ok.clone();
            body[key] = value;
            body
        };

        let error = refused(with("cron", json!("* * * *"))).await;
        assert!(
            error.starts_with("invalid cron expression \"* * * *\": "),
            "{error}"
        );
        let error = refused(with("cron", json!("0 0 * * * *"))).await;
        assert!(error.starts_with("invalid cron expression"), "{error}");
        let error = refused(with("cron", json!("99 * * * *"))).await;
        assert!(error.starts_with("invalid cron expression"), "{error}");
        let error = refused(with("timezone", json!("Mars/Olympus"))).await;
        assert_eq!(error, "unknown time zone \"Mars/Olympus\"");
        let error = refused(with("script", json!("absent"))).await;
        assert_eq!(error, "there's no script named \"absent\"");
        let error = refused(with("script", json!("../x"))).await;
        assert_eq!(error, "there's no script named \"../x\"");
        let error = refused(with("script", json!("broken"))).await;
        assert_eq!(error, "broken/script.yml: `command` is required");
        let error = refused(with("params", json!({"n": "one"}))).await;
        assert!(error.contains("/n"), "{error}");
        let error = refused(with("params", json!({}))).await;
        assert!(error.contains("\"n\""), "{error}");
        refused(with("params", json!([1]))).await;
        let (status, _) = api
            .call(Method::POST, "/schedules", Some(with("unknown", json!(1))))
            .await;
        assert!(status.is_client_error());
        let (status, _) = api
            .call(Method::POST, "/schedules", Some(json!({"script": "typed"})))
            .await;
        assert!(status.is_client_error());
        // None of these was saved.
        let (_, listed) = api.call(Method::GET, "/schedules", None).await;
        assert_eq!(listed, json!([]));

        // Changes are checked the same way, and leave the schedule as it was.
        let schedule = api.schedule(ok.clone()).await;
        let path = format!("/schedules/{}", schedule["id"]);
        for change in [
            json!({"cron": "every minute"}),
            json!({"timezone": "Nowhere"}),
            json!({"params": {"n": "x"}}),
            json!({"script": "absent"}),
            json!({"enabled": true, "cron": "60 * * * *"}),
        ] {
            let (status, body) = api.call(Method::PATCH, &path, Some(change.clone())).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{change}: {body}");
        }
        let (_, got) = api.call(Method::GET, &path, None).await;
        assert_eq!(got["cron"], "* * * * *");
        assert_eq!(got["params"], json!({"n": 1}));

        // Once the script is gone, the schedule can still be disabled.
        std::fs::remove_dir_all(api.scripts.join("typed")).unwrap();
        let (status, got) = api
            .call(Method::PATCH, &path, Some(json!({"enabled": false})))
            .await;
        assert_eq!(status, StatusCode::OK, "{got}");
    }

    #[tokio::test]
    async fn a_schedule_runs_when_due_skips_while_its_run_goes_on_and_stops_when_disabled() {
        let api = Api::new().await;
        api.script(
            "slow",
            "image: alpine\ncommand: [env:BRX_USERNAME sleep:10000]\n",
        );
        let schedule = api
            .schedule(json!({"script": "slow", "cron": "* * * * *", "params": {"a": 1}}))
            .await;
        let id = schedule["id"].clone();
        let path = format!("/schedules/{id}");

        // First seen at 10:00:30: due at 10:01, not before.
        let next = api
            .scheduler
            .tick(at("2026-11-15T10:00:30Z"))
            .await
            .unwrap();
        assert_eq!(next, Some(at("2026-11-15T10:01:00Z")));
        assert!(api.runs().await.is_empty());
        api.scheduler
            .tick(at("2026-11-15T10:00:59Z"))
            .await
            .unwrap();
        assert!(api.runs().await.is_empty());

        let next = api
            .scheduler
            .tick(at("2026-11-15T10:01:00.2Z"))
            .await
            .unwrap();
        assert_eq!(next, Some(at("2026-11-15T10:02:00Z")));
        let runs = api.runs().await;
        assert_eq!(runs.len(), 1);
        let run = &runs[0];
        assert_eq!(run["source"], "schedule");
        assert_eq!(run["source_ref"], id.to_string());
        assert_eq!(
            (&run["user_id"], &run["username"]),
            (&json!(1), &json!("admin"))
        );
        assert_eq!(run["params"], json!({"a": 1}));
        let first = run["id"].clone();
        api.until(&first, |run| run["output"] == "BRX_USERNAME=admin\n")
            .await;

        // Still running at 10:02: skipped.
        api.scheduler
            .tick(at("2026-11-15T10:02:00Z"))
            .await
            .unwrap();
        assert_eq!(api.runs().await.len(), 1);
        let (_, got) = api.call(Method::GET, &path, None).await;
        assert_eq!(got["last_skipped_at"], "2026-11-15T10:02:00.000Z");
        assert_eq!(got["last_run"]["id"], first);
        assert_eq!(got["last_run"]["status"], "running");

        // Once it ended, the next time runs again.
        api.call(Method::POST, &format!("/runs/{first}/stop"), None)
            .await;
        api.scheduler
            .tick(at("2026-11-15T10:03:00Z"))
            .await
            .unwrap();
        let runs = api.runs().await;
        assert_eq!(runs.len(), 2);
        let (_, got) = api.call(Method::GET, &path, None).await;
        assert_eq!(got["last_run"]["id"], runs[1]["id"]);
        api.call(Method::POST, &format!("/runs/{}/stop", runs[1]["id"]), None)
            .await;

        // Disabled: nothing more.
        api.call(Method::PATCH, &path, Some(json!({"enabled": false})))
            .await;
        let next = api
            .scheduler
            .tick(at("2026-11-15T10:04:00Z"))
            .await
            .unwrap();
        assert_eq!(next, None);
        api.scheduler
            .tick(at("2026-11-15T10:05:00Z"))
            .await
            .unwrap();
        assert_eq!(api.runs().await.len(), 2);

        // Enabled again at 10:05:30: it counts from then, so 10:06 is its first time.
        api.call(Method::PATCH, &path, Some(json!({"enabled": true})))
            .await;
        let next = api
            .scheduler
            .tick(at("2026-11-15T10:05:30Z"))
            .await
            .unwrap();
        assert_eq!(next, Some(at("2026-11-15T10:06:00Z")));
        assert_eq!(api.runs().await.len(), 2);

        // A new cron expression counts from when it's seen.
        api.call(Method::PATCH, &path, Some(json!({"cron": "0 12 * * *"})))
            .await;
        let next = api
            .scheduler
            .tick(at("2026-11-15T10:05:40Z"))
            .await
            .unwrap();
        assert_eq!(next, Some(at("2026-11-15T12:00:00Z")));
        api.scheduler
            .tick(at("2026-11-15T10:06:00Z"))
            .await
            .unwrap();
        assert_eq!(api.runs().await.len(), 2);

        // Deleted: gone from the scheduler too, its runs stay.
        api.call(Method::DELETE, &path, None).await;
        let next = api
            .scheduler
            .tick(at("2026-11-15T12:00:00Z"))
            .await
            .unwrap();
        assert_eq!(next, None);
        assert_eq!(api.runs().await.len(), 2);
    }

    #[tokio::test]
    async fn times_missed_while_down_are_not_run_afterwards() {
        let api = Api::new().await;
        api.script("quick", "image: alpine\ncommand: [print:hi]\n");
        api.schedule(json!({"script": "quick", "cron": "*/5 * * * *"}))
            .await;
        api.scheduler
            .tick(at("2026-11-15T10:01:00Z"))
            .await
            .unwrap();

        // The package was down from 10:02 to 11:31: a new scheduler starts counting at 11:31.
        let restarted = Scheduler::new(api.runner.clone());
        let next = restarted.tick(at("2026-11-15T11:31:00Z")).await.unwrap();
        assert_eq!(next, Some(at("2026-11-15T11:35:00Z")));
        assert!(api.runs().await.is_empty());
        restarted.tick(at("2026-11-15T11:35:00Z")).await.unwrap();
        assert_eq!(api.runs().await.len(), 1);

        // A wake-up much later than the time (a suspended host) misses it too.
        let next = restarted.tick(at("2026-11-15T11:42:00Z")).await.unwrap();
        assert_eq!(next, Some(at("2026-11-15T11:45:00Z")));
        assert_eq!(api.runs().await.len(), 1);
    }

    #[tokio::test]
    async fn a_schedule_whose_script_is_gone_or_changed_fails_its_runs_and_stays() {
        let api = Api::new().await;
        api.script("gone", "image: alpine\ncommand: [print:hi]\n");
        let schedule = api
            .schedule(json!({"script": "gone", "cron": "0 * * * *", "timezone": "Europe/Budapest", "params": {"n": 1}}))
            .await;
        api.scheduler
            .tick(at("2026-11-15T10:30:00Z"))
            .await
            .unwrap();

        std::fs::remove_dir_all(api.scripts.join("gone")).unwrap();
        api.scheduler
            .tick(at("2026-11-15T11:00:00Z"))
            .await
            .unwrap();
        let runs = api.runs().await;
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0]["status"], "failed");
        assert_eq!(runs[0]["error"], "there's no script named \"gone\"");
        assert_eq!(runs[0]["source"], "schedule");
        assert_eq!(runs[0]["source_ref"], schedule["id"].to_string());
        assert!(runs[0]["ended_at"].is_string());

        // Back, with a schema the params no longer fit.
        api.script(
            "gone",
            "image: alpine\ncommand: [print:hi]\nparameters: {type: object, properties: {n: {type: string}}}\n",
        );
        api.scheduler
            .tick(at("2026-11-15T12:00:00Z"))
            .await
            .unwrap();
        let runs = api.runs().await;
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[1]["status"], "failed");
        assert!(
            runs[1]["error"].as_str().unwrap().contains("/n"),
            "{}",
            runs[1]
        );

        let (_, got) = api
            .call(Method::GET, &format!("/schedules/{}", schedule["id"]), None)
            .await;
        assert_eq!(got["enabled"], true);
        assert_eq!(got["last_run"]["status"], "failed");
        assert_eq!(got["last_run"]["id"], runs[1]["id"]);
    }

    #[tokio::test]
    async fn the_app_serves_the_skills_and_no_tools() {
        let api = Api::new().await;
        let status = |method: Method, path: &str| {
            let request = Request::builder()
                .method(method)
                .uri(path)
                .header("x-brxsys-source-pkg", "agent")
                .header("content-type", "application/json")
                .body(Body::from("{}"))
                .unwrap();
            let root = api.root.clone();
            async move { root.oneshot(request).await.unwrap().status() }
        };
        assert_eq!(status(Method::GET, "/ai/v1/skills").await, StatusCode::OK);
        assert_eq!(
            status(Method::GET, "/ai/v1/tools").await,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            status(Method::POST, "/ai/v1/tools/run").await,
            StatusCode::NOT_FOUND
        );
        assert_eq!(status(Method::GET, "/api/health").await, StatusCode::OK);
    }

    #[tokio::test]
    async fn runs_the_agent_s_tools_started_still_load() {
        let api = Api::new().await;
        sqlx::query(
            "INSERT INTO runs (script, status, exit_code, output, user_id, username, source)
             VALUES ('hello', 'succeeded', 0, CAST('hi' AS BLOB), 1, 'user 1', 'tool')",
        )
        .execute(api.runner.db())
        .await
        .unwrap();
        let run = api.get(&json!(1)).await;
        assert_eq!(run["source"], "tool");
        assert_eq!(run["output"], "hi");
        let runs = api.runs().await;
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0]["source"], "tool");
    }
}
