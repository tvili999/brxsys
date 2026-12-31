//! Tests of the package through its APIs, with the mock GitLab as the server.

mod accounts;
mod commits;
mod discussions;
mod failures;
mod graph;
mod listing;
mod merging;
mod projects;
mod reviews;
mod security;
mod servers;

use std::{
    io,
    sync::{Arc, Mutex, Once, PoisonError},
    time::Duration,
};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header::CONTENT_TYPE},
};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::net::TcpListener;
use tower::ServiceExt;

use crate::{AppState, app, gitlab, store::Store};

const LIMITS: gitlab::Limits = gitlab::Limits {
    request: Duration::from_millis(400),
    total: Duration::from_secs(3),
    pause: Duration::from_millis(20),
};

/// Everything the tests logged, at the most detailed level.
static LOG: Mutex<Vec<u8>> = Mutex::new(Vec::new());

struct Log;

impl io::Write for Log {
    fn write(&mut self, text: &[u8]) -> io::Result<usize> {
        LOG.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend(text);
        Ok(text.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Serves a router on this machine. The address has a slash at its end.
async fn serve(router: impl FnOnce(&str) -> Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/", listener.local_addr().unwrap());
    let router = router(&address);
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    address
}

/// A mock GitLab under a path of its host.
async fn mock(path: &str) -> String {
    let host = serve(|address| brxsys_mock_gitlab::router(&format!("{address}{path}"))).await;
    match path {
        "" => host,
        path => format!("{host}{path}/"),
    }
}

/// The mock's own API, to change what it does and to see what arrived.
async fn control(address: &str, method: Method, path: &str, body: Value) -> Value {
    let url = format!("{address}mock/{path}");
    let request = reqwest::Client::new().request(method, url).json(&body);
    let response = request.send().await.unwrap().error_for_status().unwrap();
    serde_json::from_slice(&response.bytes().await.unwrap()).unwrap_or_default()
}

async fn fail(address: &str, failure: Value) {
    control(address, Method::POST, "failures", failure).await;
}

/// The requests that arrived at the mock, newest first.
async fn arrived(address: &str) -> Vec<Value> {
    let answer = control(address, Method::GET, "requests", Value::Null).await;
    answer["requests"].as_array().unwrap().clone()
}

struct World {
    app: Router,
    _dir: TempDir,
}

const ANNA: &str = "1";
const BEN: &str = "2";

/// The merge request with every kind of change.
const SHOP: &str = "example/platform/web/shop/-/merge_requests/1";

impl World {
    async fn new() -> Self {
        static LOGGING: Once = Once::new();
        LOGGING.call_once(|| {
            tracing_subscriber::fmt()
                .with_env_filter("trace")
                .with_writer(|| Log)
                .init();
        });
        let dir = tempfile::tempdir().unwrap();
        let state = AppState {
            store: Arc::new(Store::open(dir.path()).await.unwrap()),
            gitlab: Arc::new(gitlab::Gitlab::new(LIMITS)),
            keys: Arc::default(),
            allow_http: true,
        };
        Self {
            app: app(state, None),
            _dir: dir,
        }
    }

    /// With the server set up, and Anna and Ben connected to it.
    async fn connected(address: &str) -> Self {
        let world = Self::new().await;
        world.add(address).await;
        for (user, token) in [(ANNA, "mock-anna"), (BEN, "mock-ben")] {
            let (status, answer) = world.connect(user, address, token).await;
            assert_eq!(status, StatusCode::NO_CONTENT, "{answer}");
        }
        world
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

    /// Connects at the first server, as one who saw it at the address.
    async fn connect(&self, user: &str, address: &str, token: &str) -> (StatusCode, Value) {
        let body = json!({ "address": address, "token": token });
        self.call(user, Method::PUT, "/api/servers/1/account", body)
            .await
    }

    async fn review(&self, user: &str, url: &str) -> (StatusCode, Value) {
        self.get(user, &format!("/review/v1/review?url={url}"))
            .await
    }

    async fn files(&self, user: &str, url: &str, version: &str) -> (StatusCode, Value) {
        let path = format!("/review/v1/files?url={url}&version={version}");
        self.get(user, &path).await
    }
}
