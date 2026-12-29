//! Tests of the package through its API.

mod servers;

use std::sync::Arc;

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header::CONTENT_TYPE},
};
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;

use crate::{AppState, app, store::Store};

struct World {
    app: Router,
    _dir: TempDir,
}

const ANNA: &str = "1";
const BEN: &str = "2";

impl World {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState {
            store: Arc::new(Store::open(dir.path()).await.unwrap()),
            allow_http: true,
        };
        Self {
            app: app(state, None),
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
            .header(CONTENT_TYPE, "application/json");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = request.body(Body::from(body.to_string())).unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.headers()["cache-control"], "no-store");
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let text = String::from_utf8(body.to_vec()).unwrap();
        assert!(!text.contains("mock-"), "an answer has a token: {text}");
        (status, serde_json::from_str(&text).unwrap_or_default())
    }

    async fn call(
        &self,
        user: &str,
        method: Method,
        path: &str,
        body: Value,
    ) -> (StatusCode, Value) {
        self.send(method, path, &[("x-brxsys-user", user)], body)
            .await
    }

    async fn get(&self, user: &str, path: &str) -> (StatusCode, Value) {
        self.call(user, Method::GET, path, Value::Null).await
    }

    async fn add(&self, address: &str) {
        let form = json!({ "name": "Example", "address": address });
        let (status, answer) = self.call(ANNA, Method::POST, "/api/servers", form).await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{answer}");
    }
}
