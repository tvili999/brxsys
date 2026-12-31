//! Lets other packages find tasks by a value in their metadata (see `brxsys-task-lookup-api`).

use axum::{Json, Router, extract::State, routing::post};
use brxsys_task_lookup_api::{Found, Lookup, MAX_VALUES, TASKS_PATH, Task};
use sqlx::{FromRow, QueryBuilder};

use crate::{AppState, error::ApiError, metadata, user::User};

pub fn router() -> Router<AppState> {
    Router::new().route(TASKS_PATH, post(find))
}

#[derive(FromRow)]
struct Row {
    value: String,
    id: i64,
    title: String,
    board_id: i64,
    board: String,
    column: String,
    done: bool,
}

async fn find(
    user: User,
    State(state): State<AppState>,
    Json(Lookup { name, values }): Json<Lookup>,
) -> Result<Json<Found>, ApiError> {
    if user.id.is_none() {
        return Err(ApiError::UserRequired);
    }
    metadata::check_name(&name)?;
    if values.len() > MAX_VALUES {
        return Err(ApiError::BadRequest(format!(
            "at most {MAX_VALUES} values can be looked up at once"
        )));
    }
    let mut found = Found {
        tasks: values.into_iter().map(|value| (value, vec![])).collect(),
    };
    let mut query = QueryBuilder::new(
        "SELECT m.value, t.id, t.title, t.board_id, b.name AS board, c.name AS \"column\", c.done
         FROM task_metadata m JOIN tasks t ON t.id = m.task_id JOIN boards b ON b.id = t.board_id
             JOIN columns c ON c.id = t.column_id
         WHERE m.name = ",
    );
    query.push_bind(name).push(" AND m.value IN (");
    let mut list = query.separated(", ");
    for value in found.tasks.keys() {
        list.push_bind(value.clone());
    }
    query.push(") ORDER BY c.done, t.id DESC");
    let rows: Vec<Row> = query.build_query_as().fetch_all(&state.db).await?;
    for row in rows {
        found.tasks.entry(row.value).or_default().push(Task {
            id: row.id,
            title: row.title,
            board: row.board,
            column: row.column,
            done: row.done,
            path: format!("/#/board/{}/task/{}", row.board_id, row.id),
        });
    }
    Ok(Json(found))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use axum::{
        body::{Body, to_bytes},
        http::{Method, Request, StatusCode},
    };
    use serde_json::{Value, json};
    use tower::ServiceExt;

    use super::*;
    use crate::{agent::Agent, automations::Automations, events::Events, scripts::Scripts};

    const USER: &[(&str, &str)] = &[("x-brxsys-user", "1"), ("x-brxsys-username", "alice")];

    struct App {
        router: Router,
        _dir: tempfile::TempDir,
    }

    impl App {
        async fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let state = AppState {
                db: crate::db::open(&dir.path().join("board.db")).await.unwrap(),
                events: Events::new(),
                files: dir.path().to_path_buf().into(),
                // Nothing answers there: no test here gets as far as an agent.
                automations: Arc::new(Automations::new(
                    Agent::at("http://127.0.0.1:9"),
                    Scripts::at("http://127.0.0.1:9"),
                    "kanban".into(),
                )),
                views: Default::default(),
            };
            Self {
                router: crate::app(state, None),
                _dir: dir,
            }
        }

        async fn send(
            &self,
            method: Method,
            path: &str,
            headers: &[(&str, &str)],
            body: Value,
        ) -> (StatusCode, Value) {
            let mut request = Request::builder()
                .method(method)
                .uri(path)
                .header("content-type", "application/json");
            for (name, value) in headers {
                request = request.header(*name, *value);
            }
            let request = request.body(Body::from(body.to_string())).unwrap();
            let response = self.router.clone().oneshot(request).await.unwrap();
            let status = response.status();
            let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
            (
                status,
                serde_json::from_slice(&bytes).unwrap_or(Value::Null),
            )
        }

        async fn ok(&self, method: Method, path: &str, body: Value) -> Value {
            let (status, answer) = self.send(method, path, USER, body).await;
            assert!(status.is_success(), "{path}: {status} {answer}");
            answer
        }

        /// A board with the columns Open and Closed: its id and theirs.
        async fn board(&self, name: &str) -> (i64, [i64; 2]) {
            let columns = json!([{ "name": "Open" }, { "name": "Closed", "done": true }]);
            let new = json!({ "name": name, "columns": columns });
            let id = self.ok(Method::POST, "/api/boards", new).await["id"]
                .as_i64()
                .unwrap();
            let path = format!("/api/boards/{id}");
            let board = self.ok(Method::GET, &path, Value::Null).await;
            let column = |n: usize| board["columns"][n]["id"].as_i64().unwrap();
            (id, [column(0), column(1)])
        }

        async fn task(&self, board: i64, column: i64, title: &str, metadata: Value) -> i64 {
            let new = json!({
                "board_id": board, "column_id": column, "title": title, "metadata": metadata,
            });
            self.ok(Method::POST, "/api/tasks", new).await["id"]
                .as_i64()
                .unwrap()
        }

        async fn look_up(&self, body: Value) -> (StatusCode, Value) {
            self.send(Method::POST, TASKS_PATH, USER, body).await
        }

        /// The ids of the tasks found for each value.
        async fn ids(&self, name: &str, values: &[&str]) -> Value {
            let (status, mut answer) = self
                .look_up(json!({ "name": name, "values": values }))
                .await;
            assert_eq!(status, StatusCode::OK, "{answer}");
            for tasks in answer["tasks"].as_object_mut().unwrap().values_mut() {
                *tasks = tasks
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|task| task["id"].clone())
                    .collect();
            }
            answer["tasks"].take()
        }
    }

    #[test]
    fn the_manifest_has_the_label() {
        let manifest: Value = serde_json::from_str(include_str!("../../manifest.json")).unwrap();
        assert_eq!(
            manifest["labels"][brxsys_task_lookup_api::LABEL],
            brxsys_task_lookup_api::VERSION
        );
    }

    #[tokio::test]
    async fn answers_the_tasks_of_each_value() {
        let app = App::new().await;
        let (one, [open, _]) = app.board("One").await;
        let (two, [_, closed]) = app.board("Two").await;
        let a = app
            .task(one, open, "a", json!({ "mr": "x/1", "other": "x/3" }))
            .await;
        let b = app.task(two, closed, "b", json!({ "mr": "x/2" })).await;
        app.task(one, open, "c", json!({})).await;

        let lookup = json!({ "name": "mr", "values": ["x/2", "x/1", "x/3", "x/1"] });
        let (status, answer) = app.look_up(lookup).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            answer,
            json!({ "tasks": {
                "x/1": [{ "id": a, "title": "a", "board": "One", "column": "Open", "done": false,
                    "path": format!("/#/board/{one}/task/{a}") }],
                "x/2": [{ "id": b, "title": "b", "board": "Two", "column": "Closed", "done": true,
                    "path": format!("/#/board/{two}/task/{b}") }],
                // Another name has it.
                "x/3": [],
            } })
        );
        assert_eq!(app.ids("mr", &[]).await, json!({}));
        assert_eq!(app.ids("unknown", &["x/1"]).await, json!({ "x/1": [] }));
    }

    #[tokio::test]
    async fn tasks_with_one_value_are_open_first_then_newest() {
        let app = App::new().await;
        let (one, [open, closed]) = app.board("One").await;
        let (two, [open_too, _]) = app.board("Two").await;
        let mr = || json!({ "mr": "x" });
        let old = app.task(one, open, "old", mr()).await;
        let done = app.task(one, closed, "done", mr()).await;
        let new = app.task(two, open_too, "new", mr()).await;
        let last = app.task(one, closed, "done last", mr()).await;
        assert_eq!(
            app.ids("mr", &["x"]).await,
            json!({ "x": [new, old, last, done] })
        );
    }

    #[tokio::test]
    async fn the_comparison_is_exact() {
        let app = App::new().await;
        let (b, [open, _]) = app.board("One").await;
        let t = app
            .task(b, open, "t", json!({ "mr": "https://example.com/É" }))
            .await;
        let others = [
            "https://example.com/é",
            "HTTPS://example.com/É",
            "https://example.com/É/",
            " https://example.com/É",
            "",
        ];
        for other in others {
            assert_eq!(app.ids("mr", &[other]).await, json!({ other: [] }));
        }
        let same = "https://example.com/É";
        assert_eq!(app.ids("mr", &[same]).await, json!({ same: [t] }));
    }

    #[tokio::test]
    async fn a_removed_or_replaced_value_is_not_found() {
        let app = App::new().await;
        let (b, [open, _]) = app.board("One").await;
        let t = app.task(b, open, "t", json!({ "mr": "x" })).await;
        let path = format!("/api/tasks/{t}/metadata/mr");
        app.ok(Method::PUT, &path, json!({ "value": "y" })).await;
        assert_eq!(
            app.ids("mr", &["x", "y"]).await,
            json!({ "x": [], "y": [t] })
        );
        app.ok(Method::DELETE, &path, Value::Null).await;
        assert_eq!(
            app.ids("mr", &["x", "y"]).await,
            json!({ "x": [], "y": [] })
        );
    }

    #[tokio::test]
    async fn refuses_too_many_values_and_bad_names() {
        let app = App::new().await;
        let many = |count: usize| {
            let values: Vec<_> = (0..count).map(|n| n.to_string()).collect();
            json!({ "name": "mr", "values": values })
        };
        let (status, answer) = app.look_up(many(MAX_VALUES)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(answer["tasks"].as_object().unwrap().len(), MAX_VALUES);
        let (status, answer) = app.look_up(many(MAX_VALUES + 1)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(
            answer["error"],
            "at most 100 values can be looked up at once"
        );

        let long = "n".repeat(65);
        for name in ["", "MR", "a b", "a/b", "é", ".", "..", &long] {
            let (status, answer) = app.look_up(json!({ "name": name, "values": ["x"] })).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{name}");
            let error = answer["error"].as_str().unwrap();
            assert!(error.starts_with("a metadata name"), "{error}");
        }
    }

    #[tokio::test]
    async fn needs_a_user() {
        let app = App::new().await;
        let lookup = || json!({ "name": "mr", "values": ["x"] });
        for headers in [&[][..], &[("x-brxsys-source-pkg", "repos")]] {
            let (status, answer) = app.send(Method::POST, TASKS_PATH, headers, lookup()).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{headers:?}");
            assert!(answer["error"].is_string() && answer.get("tasks").is_none());
        }
        // A package may ask for a user.
        let headers = [USER, &[("x-brxsys-source-pkg", "agent")]].concat();
        let (status, _) = app.send(Method::POST, TASKS_PATH, &headers, lookup()).await;
        assert_eq!(status, StatusCode::OK);
    }
}
