//! The HTTP API under `/api`. Everything but `/health` needs a signed-in user.

use axum::{Json, Router, routing::get};
use serde::Serialize;

use crate::{
    AppState, attachments, automations, boards, comments, events, folders, metadata, pipelines,
    settings, task_views, tasks, types,
};

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .merge(folders::router())
        .merge(boards::router())
        .merge(tasks::router())
        .merge(comments::router())
        .merge(metadata::router())
        .merge(attachments::router())
        .merge(types::router())
        .merge(events::router())
        .merge(settings::router())
        .merge(pipelines::router())
        .merge(automations::router())
        .merge(task_views::router())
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
    use axum::{
        body::{Body, to_bytes},
        http::{Method, Request, StatusCode},
    };
    use futures_util::{StreamExt, future::join_all};
    use serde_json::{Value, json};
    use tower::ServiceExt;

    use std::{sync::Arc, time::Duration};

    use crate::{
        AppState,
        agent::Agent,
        automations::Automations,
        events::{Change, Events},
        scripts::Scripts,
        user::User,
    };

    struct Api {
        app: axum::Router,
        state: AppState,
        dir: tempfile::TempDir,
    }

    impl Api {
        async fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let db = crate::db::open(&dir.path().join("board.db")).await.unwrap();
            let state = AppState {
                db,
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
                app: super::router(state.clone()),
                state,
                dir,
            }
        }

        async fn send(
            &self,
            method: Method,
            path: &str,
            body: Body,
            user: &str,
        ) -> (StatusCode, Value) {
            let request = Request::builder()
                .method(method)
                .uri(path)
                .header("x-brxsys-user", "1")
                .header("x-brxsys-username", user)
                .header("content-type", "application/json")
                .body(body)
                .unwrap();
            let response = self.app.clone().oneshot(request).await.unwrap();
            let status = response.status();
            let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
            (
                status,
                serde_json::from_slice(&bytes).unwrap_or(Value::Null),
            )
        }

        async fn call(&self, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
            let body = if body.is_null() {
                Body::empty()
            } else {
                Body::from(body.to_string())
            };
            self.send(method, path, body, "alice").await
        }

        /// The response's body, after checking the call worked.
        async fn ok(&self, method: Method, path: &str, body: Value) -> Value {
            let (status, value) = self.call(method, path, body).await;
            assert!(status.is_success(), "{path}: {status} {value}");
            value
        }
    }

    /// A board with the default columns: its id and its columns' ids.
    async fn board(api: &Api, name: &str, folder: Option<i64>) -> (i64, Vec<i64>) {
        let board = api
            .ok(
                Method::POST,
                "/boards",
                json!({ "name": name, "folder_id": folder }),
            )
            .await;
        let id = board["id"].as_i64().unwrap();
        let view = api
            .ok(Method::GET, &format!("/boards/{id}"), Value::Null)
            .await;
        let columns = view["columns"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["id"].as_i64().unwrap())
            .collect();
        (id, columns)
    }

    async fn task(api: &Api, board: i64, title: &str, extra: Value) -> i64 {
        let mut body = json!({ "board_id": board, "title": title });
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        api.ok(Method::POST, "/tasks", body).await["id"]
            .as_i64()
            .unwrap()
    }

    #[tokio::test]
    async fn needs_a_user() {
        let api = Api::new().await;
        let request = Request::builder().uri("/tree").body(Body::empty()).unwrap();
        let response = api.app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn the_stream_tells_when_the_task_views_change() {
        let api = Api::new().await;
        let views = || api.ok(Method::GET, "/task-views", Value::Null);
        // Not known yet, which isn't the same as none.
        assert_eq!(views().await, Value::Null);
        let request = Request::get("/events/stream")
            .header("x-brxsys-user", "1")
            .body(Body::empty())
            .unwrap();
        let response = api.app.clone().oneshot(request).await.unwrap();
        let mut stream = response.into_body().into_data_stream();
        let ready = stream.next().await.unwrap().unwrap();
        assert!(ready.starts_with(b"event: ready"));
        api.state.views.set(vec![]);
        let told = stream.next().await.unwrap().unwrap();
        assert!(told.starts_with(b"event: views"), "{told:?}");
        assert_eq!(views().await, json!([]));
    }

    #[tokio::test]
    async fn folders_hold_boards_and_deleting_one_keeps_them() {
        let api = Api::new().await;
        let project = api
            .ok(Method::POST, "/folders", json!({ "name": "brxsys" }))
            .await["id"]
            .as_i64()
            .unwrap();
        let sub = api
            .ok(
                Method::POST,
                "/folders",
                json!({ "name": "Ops", "parent_id": project }),
            )
            .await["id"]
            .as_i64()
            .unwrap();
        let (b, _) = board(&api, "Incidents", Some(sub)).await;

        // Not into itself, however deep.
        let (status, _) = api
            .call(
                Method::PATCH,
                &format!("/folders/{project}"),
                json!({ "parent_id": sub }),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        api.ok(Method::DELETE, &format!("/folders/{sub}"), Value::Null)
            .await;
        let tree = api.ok(Method::GET, "/tree", Value::Null).await;
        assert_eq!(tree["folders"].as_array().unwrap().len(), 1);
        assert_eq!(tree["boards"][0]["id"], b);
        assert_eq!(tree["boards"][0]["folder_id"], project);

        api.ok(
            Method::PATCH,
            &format!("/boards/{b}"),
            json!({ "folder_id": null }),
        )
        .await;
        let tree = api.ok(Method::GET, "/tree", Value::Null).await;
        assert_eq!(tree["boards"][0]["folder_id"], Value::Null);
    }

    #[tokio::test]
    async fn columns_can_be_edited_but_not_emptied_of_tasks() {
        let api = Api::new().await;
        let (b, cols) = board(&api, "Dev", None).await;
        let review = api
            .ok(
                Method::POST,
                &format!("/boards/{b}/columns"),
                json!({ "name": "Review" }),
            )
            .await["id"]
            .as_i64()
            .unwrap();
        let order = api
            .ok(
                Method::POST,
                &format!("/columns/{review}/move"),
                json!({ "index": 2 }),
            )
            .await;
        let names: Vec<_> = order
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["name"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(names, ["To do", "In progress", "Review", "Done"]);

        task(&api, b, "busy", json!({ "column_id": cols[0] })).await;
        let (status, _) = api
            .call(
                Method::DELETE,
                &format!("/columns/{}", cols[0]),
                Value::Null,
            )
            .await;
        assert_eq!(status, StatusCode::CONFLICT);
        api.ok(Method::DELETE, &format!("/columns/{review}"), Value::Null)
            .await;
    }

    #[tokio::test]
    async fn tasks_move_within_and_between_boards() {
        let api = Api::new().await;
        let (b1, c1) = board(&api, "One", None).await;
        let (b2, c2) = board(&api, "Two", None).await;
        let a = task(&api, b1, "a", json!({})).await;
        task(&api, b1, "b", json!({})).await;
        let c = task(&api, b1, "c", json!({})).await;

        api.ok(
            Method::POST,
            &format!("/tasks/{c}/move"),
            json!({ "column_id": c1[0], "index": 0 }),
        )
        .await;
        let titles = |view: &Value, column: i64| -> Vec<String> {
            view["tasks"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|t| t["column_id"] == column)
                .map(|t| t["title"].as_str().unwrap().to_owned())
                .collect()
        };
        let view = api
            .ok(Method::GET, &format!("/boards/{b1}"), Value::Null)
            .await;
        assert_eq!(titles(&view, c1[0]), ["c", "a", "b"]);

        let moved = api
            .ok(
                Method::POST,
                &format!("/tasks/{a}/move"),
                json!({ "column_id": c2[1], "index": 5 }),
            )
            .await;
        assert_eq!(moved["board_id"], b2);
        let view = api
            .ok(Method::GET, &format!("/boards/{b1}"), Value::Null)
            .await;
        assert_eq!(titles(&view, c1[0]), ["c", "b"]);
        let view = api
            .ok(Method::GET, &format!("/boards/{b2}"), Value::Null)
            .await;
        assert_eq!(titles(&view, c2[1]), ["a"]);
    }

    #[tokio::test]
    async fn subtasks_dependencies_and_their_cycles() {
        let api = Api::new().await;
        let (b, cols) = board(&api, "Dev", None).await;
        let epic = type_id(&api, b, "Epic").await;
        let e = task(&api, b, "Automations", json!({ "type_id": epic })).await;
        let s1 = task(&api, b, "Table", json!({ "parent_id": e })).await;
        let s2 = task(&api, b, "Runner", json!({ "parent_id": e })).await;
        let s3 = task(&api, b, "Editor", json!({ "parent_id": e })).await;

        // A parent can't be its own subtask.
        let (status, _) = api
            .call(
                Method::PATCH,
                &format!("/tasks/{e}"),
                json!({ "parent_id": s1 }),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        // s3 waits on s2, which waits on s1: s1 can't wait on s3.
        api.ok(
            Method::POST,
            &format!("/tasks/{s2}/dependencies"),
            json!({ "depends_on": s1 }),
        )
        .await;
        api.ok(
            Method::POST,
            &format!("/tasks/{s3}/dependencies"),
            json!({ "depends_on": s2 }),
        )
        .await;
        let (status, _) = api
            .call(
                Method::POST,
                &format!("/tasks/{s1}/dependencies"),
                json!({ "depends_on": s3 }),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        let view = api
            .ok(Method::GET, &format!("/boards/{b}"), Value::Null)
            .await;
        let card = |id: i64| {
            view["tasks"]
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["id"] == id)
                .unwrap()
                .clone()
        };
        assert_eq!(card(e)["subtasks"], 3);
        assert_eq!(card(s2)["waiting_on"], 1);
        assert_eq!(card(s1)["parent_title"], "Automations");

        // Done unblocks: s1 to the done column.
        api.ok(
            Method::POST,
            &format!("/tasks/{s1}/move"),
            json!({ "column_id": cols[2], "index": 0 }),
        )
        .await;
        let detail = api
            .ok(Method::GET, &format!("/tasks/{s2}"), Value::Null)
            .await;
        assert_eq!(detail["depends_on"][0]["done"], true);
        assert_eq!(detail["blocks"][0]["id"], s3);
        let detail = api
            .ok(Method::GET, &format!("/tasks/{e}"), Value::Null)
            .await;
        assert_eq!(detail["subtasks"].as_array().unwrap().len(), 3);
        // s3 still waits on s2, which isn't done.
        let s3_ref = detail["subtasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == s3)
            .unwrap()
            .clone();
        assert_eq!(s3_ref["waiting_on"], 1);
        // A task's history.
        let history = api
            .ok(Method::GET, &format!("/events?task_id={s2}"), Value::Null)
            .await;
        let kinds: Vec<_> = history
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["kind"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(kinds, ["task.dependency_added", "task.created"]);

        // Deleting the epic keeps its subtasks.
        api.ok(Method::DELETE, &format!("/tasks/{e}"), Value::Null)
            .await;
        let detail = api
            .ok(Method::GET, &format!("/tasks/{s1}"), Value::Null)
            .await;
        assert_eq!(detail["parent"], Value::Null);
    }

    #[tokio::test]
    async fn comments_belong_to_their_author() {
        let api = Api::new().await;
        let (b, _) = board(&api, "Dev", None).await;
        let t = task(&api, b, "t", json!({})).await;
        let c = api
            .ok(
                Method::POST,
                &format!("/tasks/{t}/comments"),
                json!({ "body": "**hi**" }),
            )
            .await["id"]
            .as_i64()
            .unwrap();
        let (status, _) = api
            .send(
                Method::PATCH,
                &format!("/comments/{c}"),
                Body::from(json!({ "body": "x" }).to_string()),
                "bob",
            )
            .await;
        assert_eq!(status, StatusCode::CONFLICT);
        api.ok(
            Method::PATCH,
            &format!("/comments/{c}"),
            json!({ "body": "edited" }),
        )
        .await;
        let detail = api
            .ok(Method::GET, &format!("/tasks/{t}"), Value::Null)
            .await;
        assert_eq!(detail["comments"][0]["body"], "edited");
    }

    #[tokio::test]
    async fn attachments_are_stored_and_served() {
        let api = Api::new().await;
        let (b, _) = board(&api, "Dev", None).await;
        let t = task(&api, b, "t", json!({})).await;
        let request = Request::builder()
            .method(Method::POST)
            .uri(format!("/tasks/{t}/attachments?filename=..%2Fshot.png"))
            .header("x-brxsys-user", "1")
            .header("x-brxsys-username", "alice")
            .header("content-type", "image/png")
            .body(Body::from(vec![1u8, 2, 3]))
            .unwrap();
        let response = api.app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);
        let created: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(created["filename"], "shot.png");

        let request = Request::builder()
            .uri(format!("/attachments/{}", created["id"]))
            .header("x-brxsys-user", "1")
            .body(Body::empty())
            .unwrap();
        let response = api.app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.headers()["content-type"], "image/png");
        assert!(
            response.headers()["content-disposition"]
                .to_str()
                .unwrap()
                .starts_with("inline")
        );
        assert_eq!(
            to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap()
                .as_ref(),
            [1, 2, 3]
        );

        // Deleting the task removes its files.
        api.ok(Method::DELETE, &format!("/tasks/{t}"), Value::Null)
            .await;
        let (status, _) = api
            .call(
                Method::GET,
                &format!("/attachments/{}", created["id"]),
                Value::Null,
            )
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    /// Sends `request` as alice, with the headers given.
    async fn raw(
        api: &Api,
        method: Method,
        path: &str,
        headers: &[(&str, &str)],
        body: Body,
    ) -> axum::response::Response {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("x-brxsys-user", "1")
            .header("x-brxsys-username", "alice");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        api.app
            .clone()
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap()
    }

    async fn body_of(response: axum::response::Response) -> Vec<u8> {
        to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec()
    }

    /// The names in the attachments dir: stored files and any temp files left behind.
    fn stored(api: &Api) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(api.dir.path().join("attachments"))
            .map(|entries| {
                entries
                    .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }

    #[tokio::test]
    async fn attachments_are_served_in_ranges() {
        let api = Api::new().await;
        let (b, _) = board(&api, "Dev", None).await;
        let t = task(&api, b, "t", json!({})).await;
        let bytes: Vec<u8> = (0..100u8).collect();
        let response = raw(
            &api,
            Method::POST,
            &format!("/tasks/{t}/attachments?filename=clip.mp4"),
            &[("content-type", "video/mp4")],
            Body::from(bytes.clone()),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let created: Value = serde_json::from_slice(&body_of(response).await).unwrap();
        assert_eq!(created["size"], 100);
        let url = format!("/attachments/{}", created["id"]);

        // Whole: with what a client needs to ask for parts.
        let whole = raw(&api, Method::GET, &url, &[], Body::empty()).await;
        assert_eq!(whole.status(), StatusCode::OK);
        let headers = whole.headers().clone();
        assert_eq!(headers["accept-ranges"], "bytes");
        assert_eq!(headers["content-length"], "100");
        assert_eq!(headers["content-type"], "video/mp4");
        assert!(
            headers["content-disposition"]
                .to_str()
                .unwrap()
                .starts_with("attachment")
        );
        let etag = headers["etag"].to_str().unwrap().to_owned();
        let last_modified = headers["last-modified"].to_str().unwrap().to_owned();
        assert_eq!(body_of(whole).await, bytes);

        // A part, the end, and the last bytes.
        for (range, start, end) in [
            ("bytes=10-19", 10, 19),
            ("bytes=95-", 95, 99),
            ("bytes=-3", 97, 99),
            ("bytes=90-1000", 90, 99),
        ] {
            let part = raw(&api, Method::GET, &url, &[("range", range)], Body::empty()).await;
            assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT, "{range}");
            assert_eq!(
                part.headers()["content-range"],
                format!("bytes {start}-{end}/100").as_str()
            );
            assert_eq!(
                part.headers()["content-length"],
                (end - start + 1).to_string().as_str()
            );
            assert_eq!(part.headers()["etag"], etag.as_str());
            assert_eq!(body_of(part).await, bytes[start..=end]);
        }

        // Past the end: 416, saying how large it is.
        let past = raw(
            &api,
            Method::GET,
            &url,
            &[("range", "bytes=100-")],
            Body::empty(),
        )
        .await;
        assert_eq!(past.status(), StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(past.headers()["content-range"], "bytes */100");
        assert_eq!(past.headers()["accept-ranges"], "bytes");
        assert!(body_of(past).await.is_empty());

        // Several ranges, or nonsense: the whole file.
        for range in ["bytes=0-1,5-6", "bytes=5-1", "lines=1-2"] {
            let whole = raw(&api, Method::GET, &url, &[("range", range)], Body::empty()).await;
            assert_eq!(whole.status(), StatusCode::OK, "{range}");
            assert_eq!(body_of(whole).await, bytes);
        }

        // If-Range: the part while the file is the same, the whole file otherwise.
        for validator in [etag.as_str(), last_modified.as_str()] {
            let part = raw(
                &api,
                Method::GET,
                &url,
                &[("range", "bytes=0-4"), ("if-range", validator)],
                Body::empty(),
            )
            .await;
            assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT, "{validator}");
        }
        let changed = raw(
            &api,
            Method::GET,
            &url,
            &[("range", "bytes=0-4"), ("if-range", "\"other\"")],
            Body::empty(),
        )
        .await;
        assert_eq!(changed.status(), StatusCode::OK);
        assert_eq!(body_of(changed).await, bytes);

        // HEAD: the headers without the body, and no part.
        let head = raw(
            &api,
            Method::HEAD,
            &url,
            &[("range", "bytes=0-4")],
            Body::empty(),
        )
        .await;
        assert_eq!(head.status(), StatusCode::OK);
        assert_eq!(head.headers()["content-length"], "100");
        assert_eq!(head.headers()["etag"], etag.as_str());
        assert!(body_of(head).await.is_empty());

        // A missing one.
        let missing = raw(&api, Method::HEAD, "/attachments/999", &[], Body::empty()).await;
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn packages_acting_for_a_user_read_attachments() {
        let api = Api::new().await;
        let (b, _) = board(&api, "Dev", None).await;
        let t = task(&api, b, "t", json!({})).await;
        let response = raw(
            &api,
            Method::POST,
            &format!("/tasks/{t}/attachments?filename=a.txt"),
            &[("content-type", "text/plain")],
            Body::from("hello world"),
        )
        .await;
        let created: Value = serde_json::from_slice(&body_of(response).await).unwrap();
        let url = format!("/attachments/{}", created["id"]);
        // The viewer's page with its own token, and its backend for the user (`brxsys-for-user`).
        for marks in [
            &[("x-brxsys-source-pkg", "file-viewer")][..],
            &[
                ("x-brxsys-source-pkg", "file-viewer"),
                ("x-brxsys-for-user", "1"),
            ][..],
        ] {
            let mut headers = marks.to_vec();
            headers.push(("range", "bytes=6-"));
            let part = raw(&api, Method::GET, &url, &headers, Body::empty()).await;
            assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT);
            assert_eq!(body_of(part).await, b"world");
        }
    }

    #[tokio::test]
    async fn uploads_stream_up_to_200_mb() {
        let api = Api::new().await;
        let (b, _) = board(&api, "Dev", None).await;
        let t = task(&api, b, "t", json!({})).await;
        let path = format!("/tasks/{t}/attachments?filename=big.bin");
        let chunk = axum::body::Bytes::from(vec![7u8; 1024 * 1024]);
        let chunks = |count: usize| {
            Body::from_stream(futures_util::stream::iter(
                std::iter::repeat_n(chunk.clone(), count).map(Ok::<_, std::io::Error>),
            ))
        };

        // Larger than the old 25 MB limit, streamed without a length.
        let response = raw(&api, Method::POST, &path, &[], chunks(30)).await;
        assert_eq!(response.status(), StatusCode::CREATED);
        let created: Value = serde_json::from_slice(&body_of(response).await).unwrap();
        assert_eq!(created["size"], 30 * 1024 * 1024);
        assert_eq!(created["content_type"], "application/octet-stream");
        assert_eq!(stored(&api), [created["id"].to_string()]);

        // Over 200 MiB: said up front, or found while streaming. Nothing is kept.
        let too_large = (200 * 1024 * 1024 + 1).to_string();
        let declared = raw(
            &api,
            Method::POST,
            &path,
            &[("content-length", too_large.as_str())],
            Body::empty(),
        )
        .await;
        assert_eq!(declared.status(), StatusCode::PAYLOAD_TOO_LARGE);
        let response = raw(&api, Method::POST, &path, &[], chunks(201)).await;
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
        let error: Value = serde_json::from_slice(&body_of(response).await).unwrap();
        assert_eq!(error["error"], "files can be at most 200 MB");
        assert_eq!(stored(&api), [created["id"].to_string()]);

        // Empty, a missing task, a stalled client: refused, nothing left behind.
        let empty = raw(&api, Method::POST, &path, &[], Body::empty()).await;
        assert_eq!(empty.status(), StatusCode::BAD_REQUEST);
        let missing = raw(
            &api,
            Method::POST,
            "/tasks/999/attachments?filename=a.bin",
            &[],
            Body::from("x"),
        )
        .await;
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        let stalled = futures_util::stream::iter([Ok::<_, std::io::Error>(chunk.clone())])
            .chain(futures_util::stream::pending());
        let response = raw(&api, Method::POST, &path, &[], Body::from_stream(stalled)).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(stored(&api), [created["id"].to_string()]);
        let detail = api
            .ok(Method::GET, &format!("/tasks/{t}"), Value::Null)
            .await;
        assert_eq!(detail["attachments"].as_array().unwrap().len(), 1);

        // Without a file name or with a task id that isn't one: JSON errors like the rest.
        let unnamed = raw(
            &api,
            Method::POST,
            &format!("/tasks/{t}/attachments"),
            &[],
            Body::from("x"),
        )
        .await;
        assert_eq!(unnamed.status(), StatusCode::BAD_REQUEST);
        let error: Value = serde_json::from_slice(&body_of(unnamed).await).unwrap();
        assert!(error["error"].as_str().unwrap().contains("filename"));
        let odd = raw(
            &api,
            Method::POST,
            "/tasks/x/attachments?filename=a",
            &[],
            Body::from("x"),
        )
        .await;
        assert_eq!(odd.status(), StatusCode::NOT_FOUND);
        let error: Value = serde_json::from_slice(&body_of(odd).await).unwrap();
        assert_eq!(error["error"], "not found");
    }

    #[tokio::test]
    async fn parallel_uploads_wait_for_each_other() {
        let api = Api::new().await;
        let (b, _) = board(&api, "Dev", None).await;
        let t = task(&api, b, "t", json!({})).await;
        let uploads = (0..16).map(|i| {
            let path = format!("/tasks/{t}/attachments?filename=s{i}.txt");
            let api = &api;
            async move {
                raw(
                    api,
                    Method::POST,
                    &path,
                    &[],
                    Body::from(vec![b'x'; 64 * 1024]),
                )
                .await
                .status()
            }
        });
        let statuses = futures_util::future::join_all(uploads).await;
        assert!(
            statuses.iter().all(|status| *status == StatusCode::CREATED),
            "{statuses:?}"
        );
        assert_eq!(stored(&api).len(), 16);
    }

    #[tokio::test]
    async fn each_board_has_its_own_types() {
        let api = Api::new().await;
        let (b1, _) = board(&api, "Dev", None).await;
        let (b2, c2) = board(&api, "Ops", None).await;
        let names = |types: &Value| -> Vec<String> {
            types
                .as_array()
                .unwrap()
                .iter()
                .map(|t| t["name"].as_str().unwrap().to_owned())
                .collect()
        };
        let types = api
            .ok(
                Method::GET,
                &format!("/boards/{b1}/task-types"),
                Value::Null,
            )
            .await;
        assert_eq!(names(&types), ["Epic", "Story", "Task", "Bug", "Chore"]);

        // A type added to one board isn't on the other, and can't be used there.
        let spike = api
            .ok(
                Method::POST,
                &format!("/boards/{b1}/task-types"),
                json!({ "name": "Spike", "color": "peach", "icon": "zap" }),
            )
            .await["id"]
            .as_i64()
            .unwrap();
        let types = api
            .ok(
                Method::GET,
                &format!("/boards/{b2}/task-types"),
                Value::Null,
            )
            .await;
        assert!(!names(&types).contains(&"Spike".to_owned()));
        let (status, _) = api
            .call(
                Method::POST,
                "/tasks",
                json!({ "board_id": b2, "title": "x", "type_id": spike }),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let (status, _) = api
            .call(
                Method::POST,
                &format!("/boards/{b1}/task-types"),
                json!({ "name": "spike", "color": "rose", "icon": "zap" }),
            )
            .await;
        assert_eq!(status, StatusCode::CONFLICT);

        // In use, it stays.
        let t = task(&api, b1, "t", json!({ "type_id": spike })).await;
        let (status, _) = api
            .call(Method::DELETE, &format!("/task-types/{spike}"), Value::Null)
            .await;
        assert_eq!(status, StatusCode::CONFLICT);

        // Moved to a board without Spike, it becomes that board's default; a Bug stays a Bug.
        let moved = api
            .ok(
                Method::POST,
                &format!("/tasks/{t}/move"),
                json!({ "column_id": c2[0], "index": 0 }),
            )
            .await;
        assert_eq!(moved["type_id"], type_id(&api, b2, "Task").await);
        let bug = task(
            &api,
            b1,
            "b",
            json!({ "type_id": type_id(&api, b1, "Bug").await }),
        )
        .await;
        let moved = api
            .ok(
                Method::POST,
                &format!("/tasks/{bug}/move"),
                json!({ "column_id": c2[0], "index": 0 }),
            )
            .await;
        assert_eq!(moved["type_id"], type_id(&api, b2, "Bug").await);

        api.ok(Method::DELETE, &format!("/task-types/{spike}"), Value::Null)
            .await;
        // New tasks are Tasks, and cards and links carry their type's look.
        let t = task(&api, b1, "t2", json!({})).await;
        let view = api
            .ok(Method::GET, &format!("/boards/{b1}"), Value::Null)
            .await;
        let card = view["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == t)
            .unwrap()
            .clone();
        assert_eq!(
            (card["type_name"].as_str(), card["type_icon"].as_str()),
            (Some("Task"), Some("check"))
        );
        assert_eq!(view["types"].as_array().unwrap().len(), 5);
    }

    /// The board's type of that name.
    async fn type_id(api: &Api, board: i64, name: &str) -> i64 {
        let types = api
            .ok(
                Method::GET,
                &format!("/boards/{board}/task-types"),
                Value::Null,
            )
            .await;
        types
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == name)
            .unwrap()["id"]
            .as_i64()
            .unwrap()
    }

    #[tokio::test]
    async fn ids_are_never_reused() {
        let api = Api::new().await;
        let (b, _) = board(&api, "Dev", None).await;
        let first = task(&api, b, "first", json!({})).await;
        api.ok(Method::DELETE, &format!("/tasks/{first}"), Value::Null)
            .await;
        // The newest task was deleted; the next one still gets a new number, and its history is
        // its own, not the deleted one's.
        let second = task(&api, b, "second", json!({})).await;
        assert!(second > first, "{second} reused {first}");
        let history = api
            .ok(
                Method::GET,
                &format!("/events?task_id={second}"),
                Value::Null,
            )
            .await;
        assert_eq!(history.as_array().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn events_say_what_happened() {
        let api = Api::new().await;
        let (b, _) = board(&api, "Dev", None).await;
        let t = task(&api, b, "Ship it", json!({})).await;
        api.ok(
            Method::PATCH,
            &format!("/tasks/{t}"),
            json!({ "title": "Ship it now" }),
        )
        .await;
        let events = api
            .ok(Method::GET, &format!("/events?board_id={b}"), Value::Null)
            .await;
        let summaries: Vec<_> = events
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["summary"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            summaries,
            [
                format!("edited the title of #{t} “Ship it now”"),
                format!("added #{t} “Ship it” to To do"),
                "created the board “Dev”".to_owned(),
            ]
        );
    }

    #[tokio::test]
    async fn agent_limits_are_kept() {
        let api = Api::new().await;
        let defaults = api.ok(Method::GET, "/settings", Value::Null).await;
        assert_eq!(
            (
                &defaults["max_agents"],
                &defaults["max_agents_per_board"],
                &defaults["max_agents_per_task"]
            ),
            (&json!(4), &json!(2), &json!(2))
        );

        // A field left out stays; null removes the limit.
        let changed = api
            .ok(
                Method::PATCH,
                "/settings",
                json!({ "max_agents": 8, "max_agents_per_task": null }),
            )
            .await;
        assert_eq!(changed["max_agents"], 8);
        assert_eq!(changed["max_agents_per_board"], 2);
        assert!(changed["max_agents_per_task"].is_null());
        assert_eq!(api.ok(Method::GET, "/settings", Value::Null).await, changed);

        for bad in [
            json!({ "max_agents": 0 }),
            json!({ "max_agents_per_board": 101 }),
        ] {
            let (status, _) = api.call(Method::PATCH, "/settings", bad).await;
            assert_eq!(status, StatusCode::BAD_REQUEST);
        }

        let events = api.ok(Method::GET, "/events", Value::Null).await;
        assert_eq!(
            events[0]["summary"],
            "set the agent limits to 8 sessions in total, 2 tasks per board and no limit per task"
        );
        // Saving the same values again records nothing.
        api.ok(Method::PATCH, "/settings", json!({ "max_agents": 8 }))
            .await;
        let again = api.ok(Method::GET, "/events", Value::Null).await;
        assert_eq!(
            again.as_array().unwrap().len(),
            events.as_array().unwrap().len()
        );
    }

    /// The data of a task's latest event.
    async fn latest_data(api: &Api, task: i64) -> Value {
        let path = format!("/events?task_id={task}&limit=1");
        api.ok(Method::GET, &path, Value::Null).await[0]["data"].clone()
    }

    #[tokio::test]
    async fn events_name_what_they_are_about() {
        let api = Api::new().await;
        let (b, _) = board(&api, "Dev", None).await;
        let (_, other) = board(&api, "Ops", None).await;
        let parent = task(&api, b, "Parent", json!({})).await;
        let t = task(&api, b, "Ship it", json!({ "parent_id": parent })).await;
        let data = latest_data(&api, t).await;
        assert_eq!((&data["column"], &data["parent_id"]), (&json!("To do"), &json!(parent)));

        let view = api
            .ok(Method::GET, &format!("/boards/{b}"), Value::Null)
            .await;
        let bug = view["types"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "Bug")
            .unwrap();
        let changes = json!({ "type_id": bug["id"], "parent_id": null });
        api.ok(Method::PATCH, &format!("/tasks/{t}"), changes).await;
        assert_eq!(
            latest_data(&api, t).await,
            json!({ "fields": ["type", "parent"], "type": "Bug", "parent_id": null })
        );

        let to = json!({ "column_id": other[1], "index": 0 });
        api.ok(Method::POST, &format!("/tasks/{t}/move"), to).await;
        let data = latest_data(&api, t).await;
        let view = api
            .ok(Method::GET, &format!("/tasks/{t}"), Value::Null)
            .await;
        assert_eq!((&data["column"], &data["board"]), (&view["column_name"], &json!("Ops")));
    }

    #[tokio::test]
    async fn events_page_back() {
        let api = Api::new().await;
        let (b, _) = board(&api, "Dev", None).await;
        let t = task(&api, b, "0", json!({})).await;
        for title in 1..=6 {
            // Another task's events in between aren't this one's.
            task(&api, b, "other", json!({})).await;
            let title = json!({ "title": title.to_string() });
            api.ok(Method::PATCH, &format!("/tasks/{t}"), title).await;
        }
        let ids = |events: Value| -> Vec<i64> {
            let events = events.as_array().unwrap();
            events.iter().map(|e| e["id"].as_i64().unwrap()).collect()
        };
        let path = format!("/events?task_id={t}");
        let all = ids(api.ok(Method::GET, &path, Value::Null).await);
        assert_eq!(all.len(), 7);
        let mut paged = Vec::new();
        let mut page = ids(api
            .ok(Method::GET, &format!("{path}&limit=3"), Value::Null)
            .await);
        while let Some(last) = page.last().copied() {
            paged.extend(page);
            let path = format!("{path}&limit=3&before={last}");
            page = ids(api.ok(Method::GET, &path, Value::Null).await);
        }
        assert_eq!(paged, all);

        let (status, _) = api
            .call(Method::GET, &format!("{path}&before=x"), Value::Null)
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    async fn event_count(api: &Api, board: i64) -> usize {
        let path = format!("/events?board_id={board}");
        api.ok(Method::GET, &path, Value::Null)
            .await
            .as_array()
            .unwrap()
            .len()
    }

    #[tokio::test]
    async fn pipelines_are_graphs_saved_whole() {
        let api = Api::new().await;
        let (b, cols) = board(&api, "Dev", None).await;
        let (todo, doing, done) = (cols[0], cols[1], cols[2]);
        let (_, others) = board(&api, "Other", None).await;
        let path = format!("/columns/{doing}/pipeline");

        let empty = api
            .ok(Method::GET, &format!("/boards/{b}/pipelines"), Value::Null)
            .await;
        assert_eq!(empty.as_array().unwrap().len(), 3);
        assert!(empty[1]["nodes"].as_array().unwrap().is_empty());

        let agent = |key: &str, name: &str| {
            json!({ "key": key, "kind": "agent", "name": name,
                    "config": { "prompt": format!("Do {name}") } })
        };
        let link =
            |from: &str, port: &str, to: &str| json!({ "from": from, "port": port, "to": to });
        // Two steps started together and joined, a feedback loop between a check and a fixer
        // (joined with "any", as the check is reached first from the steps, later from the fixer),
        // and two ends.
        let saved = api
            .ok(
                Method::PUT,
                &path,
                json!({
                    "nodes": [
                        { "key": "s", "kind": "start", "x": 0, "y": 100 },
                        agent("impl", "Implement"),
                        agent("test", "Browser test"),
                        agent("check", "Run the checks"),
                        agent("fix", "Fix it"),
                        { "key": "j", "kind": "join" },
                        { "key": "j2", "kind": "join", "config": { "mode": "any" } },
                        { "key": "review", "kind": "move", "target_column_id": done },
                        { "key": "back", "kind": "move", "target_column_id": todo,
                          "config": { "outcome": "failure" } },
                        { "key": "flag", "kind": "fail", "name": "Give up" },
                    ],
                    "edges": [
                        link("s", "next", "impl"),
                        link("s", "next", "test"),
                        link("impl", "success", "j"),
                        link("test", "success", "j"),
                        link("j", "next", "j2"),
                        link("fix", "success", "j2"),
                        link("j2", "next", "check"),
                        link("check", "success", "review"),
                        link("check", "failure", "fix"),
                        link("fix", "failure", "back"),
                        link("impl", "failure", "flag"),
                        link("impl", "failure", "flag"),
                    ],
                }),
            )
            .await;
        let nodes = saved["nodes"].as_array().unwrap();
        let id = |i: usize| nodes[i]["id"].as_i64().unwrap();
        assert_eq!(nodes.len(), 10);
        assert_eq!(
            saved["edges"].as_array().unwrap().len(),
            11,
            "a repeated link is kept once"
        );
        assert_eq!(
            nodes[1]["config"],
            json!({ "prompt": "Do Implement", "color": "accent", "icon": "bot", "model": "",
                    "approvals": "relaxed", "max_rounds": 3, "max_nudges": 3 })
        );
        assert_eq!(nodes[5]["config"], json!({ "mode": "all" }));
        assert_eq!(nodes[6]["config"], json!({ "mode": "any" }));
        assert_eq!(nodes[7]["config"], json!({ "outcome": "success" }));
        assert_eq!(nodes[7]["target_column_id"], done);
        assert!(nodes[1]["target_column_id"].is_null());
        assert!(
            saved["edges"]
                .as_array()
                .unwrap()
                .contains(&json!({ "from": id(4), "port": "success", "to": id(6) }))
        );

        // Saving it back as it is changes nothing and records nothing.
        let count = event_count(&api, b).await;
        let again: Vec<Value> = nodes
            .iter()
            .map(|n| {
                let mut n = n.clone();
                n["key"] = json!(n["id"].to_string());
                n
            })
            .collect();
        let edges: Vec<Value> = saved["edges"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| json!({ "from": e["from"].to_string(), "port": e["port"], "to": e["to"].to_string() }))
            .collect();
        let same = api
            .ok(
                Method::PUT,
                &path,
                json!({ "nodes": again, "edges": edges }),
            )
            .await;
        assert_eq!(same, saved);
        assert_eq!(event_count(&api, b).await, count);

        // Dropping nodes drops their links; the others keep their ids.
        let kept = api
            .ok(
                Method::PUT,
                &path,
                json!({
                    "nodes": [again[0], again[1]],
                    "edges": [link(&id(0).to_string(), "next", &id(1).to_string())],
                }),
            )
            .await;
        assert_eq!(kept["nodes"][1]["id"], id(1));
        assert_eq!(
            kept["edges"],
            json!([{ "from": id(0), "port": "next", "to": id(1) }])
        );
        assert_eq!(event_count(&api, b).await, count + 1);

        let start = json!({ "key": "s", "kind": "start" });
        let a = agent("a", "A");
        for bad in [
            json!({ "nodes": [a] }),
            json!({ "nodes": [start, { "key": "t", "kind": "start" }] }),
            json!({ "nodes": [start, { "key": "s", "kind": "join" }] }),
            json!({ "nodes": [start, { "key": "i", "kind": "join" }, { "key": "j", "kind": "join" }],
                    "edges": [link("i", "next", "j"), link("j", "next", "i")] }),
            json!({ "nodes": [start, a, agent("b", "B")],
                    "edges": [link("s", "next", "a"), link("b", "success", "a")] }),
            json!({ "nodes": [start, { "key": "j", "kind": "join", "config": { "mode": "some" } }] }),
            json!({ "nodes": [start, a], "edges": [link("a", "success", "a")] }),
            json!({ "nodes": [start, a], "edges": [link("s", "branch-1", "a")] }),
            json!({ "nodes": [start, a, agent("b", "B")], "edges": [link("a", "question", "b")] }),
            json!({ "nodes": [start, a], "edges": [link("a", "success", "s")] }),
            json!({ "nodes": [start, a], "edges": [link("s", "next", "z")] }),
            json!({ "nodes": [start, { "key": "a", "kind": "agent", "name": " " }] }),
            json!({ "nodes": [start, { "key": "a", "kind": "robot" }] }),
            json!({ "nodes": [start, { "key": "a", "kind": "agent", "name": "A", "config": { "approvals": "never" } }] }),
            json!({ "nodes": [start, { "key": "a", "kind": "agent", "name": "A", "config": { "max_rounds": 0 } }] }),
            json!({ "nodes": [start, { "key": "a", "kind": "agent", "name": "A", "config": { "max_nudges": -1 } }] }),
            json!({ "nodes": [start, { "key": "a", "kind": "agent", "name": "A", "config": { "max_nudges": 11 } }] }),
            json!({ "nodes": [start, { "key": "p", "kind": "parallel" }] }),
            json!({ "nodes": [start, { "key": "m", "kind": "move", "target_column_id": doing }] }),
            json!({ "nodes": [start, { "key": "m", "kind": "move", "target_column_id": others[0] }] }),
            json!({ "nodes": [start, { "key": "m", "kind": "move", "config": { "outcome": "maybe" } }] }),
            json!({ "nodes": [{ "id": 9999, "key": "s", "kind": "start" }] }),
        ] {
            let (status, body) = api.call(Method::PUT, &path, bad.clone()).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}: {body}");
        }
        // Another column's node can't be taken over.
        let (status, _) = api
            .call(
                Method::PUT,
                &format!("/columns/{todo}/pipeline"),
                json!({ "nodes": [{ "id": id(0), "key": "s", "kind": "start" }] }),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        // A deleted column takes its pipeline along, and moves to it lose their column.
        api.ok(
            Method::PUT,
            &format!("/columns/{todo}/pipeline"),
            json!({ "nodes": [start, { "key": "m", "kind": "move", "target_column_id": done }],
                    "edges": [link("s", "next", "m")] }),
        )
        .await;
        api.ok(Method::DELETE, &format!("/columns/{done}"), Value::Null)
            .await;
        let left = api
            .ok(Method::GET, &format!("/boards/{b}/pipelines"), Value::Null)
            .await;
        assert_eq!(left.as_array().unwrap().len(), 2);
        assert_eq!(left[0]["nodes"][1]["kind"], "move");
        assert!(left[0]["nodes"][1]["target_column_id"].is_null());
    }

    /// Every change reads before it writes, so each has to see what the ones before it wrote.
    #[tokio::test]
    async fn changes_at_the_same_moment_all_succeed() {
        const COUNT: usize = 50;
        let api = Api::new().await;
        let (b, cols) = board(&api, "Dev", None).await;
        let first = task(&api, b, "first", json!({})).await;
        let mut moved = Vec::new();
        let mut waiting = Vec::new();
        for n in 0..COUNT {
            moved.push(task(&api, b, &format!("move {n}"), json!({})).await);
            waiting.push(task(&api, b, &format!("wait {n}"), json!({})).await);
        }
        let before = event_kinds(&api).await;

        let mut calls = Vec::new();
        for n in 0..COUNT {
            calls.push((
                "/tasks".to_owned(),
                json!({ "board_id": b, "title": format!("new {n}") }),
            ));
            calls.push((
                format!("/tasks/{}/move", moved[n]),
                json!({ "column_id": cols[1], "index": 0 }),
            ));
            calls.push((
                format!("/tasks/{}/dependencies", waiting[n]),
                json!({ "depends_on": first }),
            ));
        }
        let answers = join_all(
            calls
                .iter()
                .map(|(path, body)| api.call(Method::POST, path, body.clone())),
        )
        .await;
        let failed: Vec<_> = answers.iter().filter(|(s, _)| !s.is_success()).collect();
        assert!(failed.is_empty(), "{} failed: {failed:?}", failed.len());

        let after = event_kinds(&api).await;
        for kind in ["task.created", "task.moved", "task.dependency_added"] {
            let count = |kinds: &[String]| kinds.iter().filter(|k| *k == kind).count();
            assert_eq!(count(&after) - count(&before), COUNT, "{kind}");
        }
        // No two tasks of a column got the same place.
        let view = api
            .ok(Method::GET, &format!("/boards/{b}"), Value::Null)
            .await;
        for (column, tasks) in [(cols[0], 1 + 2 * COUNT), (cols[1], COUNT)] {
            let mut places: Vec<i64> = view["tasks"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|t| t["column_id"] == column)
                .map(|t| t["position"].as_i64().unwrap())
                .collect();
            places.sort_unstable();
            assert_eq!(places, (0..tasks as i64).collect::<Vec<_>>());
        }
    }

    async fn event_kinds(api: &Api) -> Vec<String> {
        let events = api.ok(Method::GET, "/events?limit=500", Value::Null).await;
        let events = events.as_array().unwrap();
        events
            .iter()
            .map(|e| e["kind"].as_str().unwrap().to_owned())
            .collect()
    }

    /// Changes waiting for their turn leave the database's connections to the reads.
    #[tokio::test]
    async fn reads_go_on_while_changes_wait() {
        let api = Api::new().await;
        let (b, _) = board(&api, "Dev", None).await;
        let user = User::new(Some(1), "alice");
        let change = Change::begin(&api.state, &user).await.unwrap();

        let creates = join_all((0..20).map(|_| task(&api, b, "new", json!({}))));
        let reads = async {
            // The creates are polled first, so they're all waiting by now.
            for _ in 0..20 {
                let read = api.ok(Method::GET, "/tree", Value::Null);
                tokio::time::timeout(Duration::from_secs(2), read)
                    .await
                    .expect("a read waited for the changes");
            }
            drop(change);
        };
        let (created, ()) = tokio::join!(biased; creates, reads);
        assert_eq!(created.len(), 20);
    }

    #[tokio::test]
    async fn metadata_is_set_replaced_and_removed() {
        let api = Api::new().await;
        let (b, cols) = board(&api, "Dev", None).await;
        let t = task(&api, b, "t", json!({ "metadata": { "branch": "1-t" } })).await;
        assert_eq!(latest_data(&api, t).await["metadata"], json!({ "branch": "1-t" }));
        // Only adding a task and moving it start automations, not this.
        let pipeline = json!({
            "nodes": [
                { "key": "s", "kind": "start", "name": "", "x": 0, "y": 0, "config": {} },
                { "key": "a", "kind": "agent", "name": "Do it", "x": 0, "y": 0, "config": {} },
            ],
            "edges": [{ "from": "s", "port": "next", "to": "a" }],
        });
        let path = format!("/columns/{}/pipeline", cols[0]);
        api.state.automations.catch_up(&api.state).await;
        api.ok(Method::PUT, &path, pipeline).await;

        let path = format!("/tasks/{t}/metadata/mr");
        for (value, before) in [("https://example.com/1", None), (" two\n<b> ", Some("https://example.com/1"))] {
            let (status, _) = api.call(Method::PUT, &path, json!({ "value": value })).await;
            assert_eq!(status, StatusCode::NO_CONTENT);
            assert_eq!(
                latest_data(&api, t).await,
                json!({ "name": "mr", "before": before, "after": value })
            );
        }
        assert_eq!(metadata_of(&api, t).await, json!({ "branch": "1-t", "mr": " two\n<b> " }));
        // The value it has already records nothing.
        let events = event_kinds(&api).await;
        api.ok(Method::PUT, &path, json!({ "value": " two\n<b> " })).await;
        assert_eq!(event_kinds(&api).await, events);

        api.ok(Method::DELETE, &path, Value::Null).await;
        assert_eq!(metadata_of(&api, t).await, json!({ "branch": "1-t" }));
        assert_eq!(
            latest_data(&api, t).await,
            json!({ "name": "mr", "before": " two\n<b> ", "after": null })
        );
        let kinds = event_kinds(&api).await;
        assert_eq!(kinds[..2], ["task.metadata_removed", "task.metadata_set"]);
        for path in [path, "/tasks/999/metadata/mr".into()] {
            let (status, _) = api.call(Method::DELETE, &path, Value::Null).await;
            assert_eq!(status, StatusCode::NOT_FOUND);
        }
        let (status, _) = api
            .call(Method::PUT, "/tasks/999/metadata/mr", json!({ "value": "x" }))
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        api.state.automations.catch_up(&api.state).await;
        let runs = api.ok(Method::GET, &format!("/tasks/{t}/runs"), Value::Null).await;
        assert_eq!(runs, json!([]));
    }

    async fn metadata_of(api: &Api, task: i64) -> Value {
        let path = format!("/tasks/{task}");
        api.ok(Method::GET, &path, Value::Null).await["metadata"].clone()
    }

    #[tokio::test]
    async fn metadata_has_limits() {
        let api = Api::new().await;
        let (b, _) = board(&api, "Dev", None).await;
        let t = task(&api, b, "t", json!({})).await;
        assert_eq!(metadata_of(&api, t).await, json!({}));
        let (longest, full) = ("n".repeat(64), "é".repeat(2000));
        for name in ["a", "0", "a.b_c-9", "...", "__proto__", &longest] {
            let path = format!("/tasks/{t}/metadata/{name}");
            api.ok(Method::PUT, &path, json!({ "value": full })).await;
        }
        let before = metadata_of(&api, t).await;

        let long = "n".repeat(65);
        for (sent, name) in [("A", "A"), ("%20a", " a"), ("a%2Fb", "a/b"), ("%C3%A9", "é"), (".", "."), ("..", ".."), (&long, &long)] {
            let path = format!("/tasks/{t}/metadata/{sent}");
            let (status, answer) = api.call(Method::PUT, &path, json!({ "value": "x" })).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{name}");
            assert!(answer["error"].as_str().unwrap().starts_with("a metadata name"), "{answer}");
            let new = json!({ "board_id": b, "title": "new", "metadata": { name: "x" } });
            let (status, _) = api.call(Method::POST, "/tasks", new).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{name}");
        }
        for (value, error) in [
            (String::new(), "the value of “a” can't be empty"),
            (" \n".into(), "the value of “a” can't be empty"),
            ("é".repeat(2001), "the value of “a” can be at most 2000 characters"),
        ] {
            let path = format!("/tasks/{t}/metadata/a");
            let (status, answer) = api.call(Method::PUT, &path, json!({ "value": value })).await;
            assert_eq!((status, &answer["error"]), (StatusCode::BAD_REQUEST, &json!(error)));
        }
        assert_eq!(metadata_of(&api, t).await, before);

        let many = |count: usize| -> Value {
            (0..count).map(|n| (format!("n{n}"), json!("x"))).collect::<serde_json::Map<_, _>>().into()
        };
        let new = json!({ "board_id": b, "title": "new", "metadata": many(51) });
        let (status, answer) = api.call(Method::POST, "/tasks", new).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(answer["error"], "a task can have at most 50 metadata values");
        // None of the refused tasks was made.
        let view = api.ok(Method::GET, &format!("/boards/{b}"), Value::Null).await;
        assert_eq!(view["tasks"].as_array().unwrap().len(), 1);
        assert!(view["tasks"][0].get("metadata").is_none());

        // A full task takes no new name, but its values can still be replaced.
        let t = task(&api, b, "full", json!({ "metadata": many(50) })).await;
        let value = json!({ "value": "y" });
        let (status, answer) = api
            .call(Method::PUT, &format!("/tasks/{t}/metadata/more"), value.clone())
            .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert!(answer["error"].as_str().unwrap().contains("50 metadata values"));
        api.ok(Method::PUT, &format!("/tasks/{t}/metadata/n7"), value).await;
        assert_eq!(metadata_of(&api, t).await["n7"], "y");
    }

    #[tokio::test]
    async fn metadata_moves_and_goes_with_its_task() {
        let api = Api::new().await;
        let (b, _) = board(&api, "One", None).await;
        let (other, cols) = board(&api, "Two", None).await;
        let values = json!({ "branch": "1-t", "mr": "https://example.com/1" });
        let t = task(&api, b, "t", json!({ "metadata": values })).await;
        let to = json!({ "column_id": cols[1], "index": 0 });
        api.ok(Method::POST, &format!("/tasks/{t}/move"), to).await;
        assert_eq!(metadata_of(&api, t).await, values);

        let left = task(&api, other, "stays", json!({ "metadata": { "a": "b" } })).await;
        api.ok(Method::DELETE, &format!("/tasks/{t}"), Value::Null).await;
        let rows: Vec<i64> = sqlx::query_scalar("SELECT task_id FROM task_metadata")
            .fetch_all(&api.state.db)
            .await
            .unwrap();
        assert_eq!(rows, [left]);
        api.ok(Method::DELETE, &format!("/boards/{other}"), Value::Null).await;
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM task_metadata")
            .fetch_one(&api.state.db)
            .await
            .unwrap();
        assert_eq!(count, 0);
    }

    #[tokio::test]
    async fn different_metadata_set_at_once_is_all_kept() {
        let api = Api::new().await;
        let (b, _) = board(&api, "Dev", None).await;
        let t = task(&api, b, "t", json!({})).await;
        // More than fit: exactly as many as fit get in.
        let paths: Vec<_> = (0..60).map(|n| format!("/tasks/{t}/metadata/n{n}")).collect();
        let sets = paths.iter().map(|path| api.call(Method::PUT, path, json!({ "value": "x" })));
        let answers = join_all(sets).await;
        let count = |status| answers.iter().filter(|(s, _)| *s == status).count();
        assert_eq!((count(StatusCode::NO_CONTENT), count(StatusCode::CONFLICT)), (50, 10));
        assert_eq!(metadata_of(&api, t).await.as_object().unwrap().len(), 50);
    }
}
