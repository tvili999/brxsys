//! For the tests: a stand-in for an Ollama server on a local port, and the app's state with it.

use std::{
    collections::VecDeque,
    convert::Infallible,
    ops::Deref,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio::sync::Notify;

use crate::{
    AppState,
    ollama::Api,
    server::{Server, Settings},
};

/// What the stand-in answers a chat request with.
pub struct Answer {
    status: StatusCode,
    body: String,
    /// Whether the response stays open after the body, as if the answer went on.
    held: bool,
}

impl Answer {
    /// A 200 with these lines.
    pub fn ok(lines: &str) -> Self {
        Self {
            status: StatusCode::OK,
            body: lines.to_owned(),
            held: false,
        }
    }

    pub fn error(status: u16, body: &str) -> Self {
        Self {
            status: StatusCode::from_u16(status).unwrap(),
            ..Self::ok(body)
        }
    }

    pub fn held(self) -> Self {
        Self { held: true, ..self }
    }
}

#[derive(Default)]
struct Fake {
    chats: Mutex<Vec<Value>>,
    answers: Mutex<VecDeque<(Answer, Arc<Notify>)>>,
}

pub struct FakeOllama {
    pub url: String,
    fake: Arc<Fake>,
}

impl FakeOllama {
    /// With a model that thinks in levels, loaded; one that sees but can't use tools; and one for
    /// embeddings.
    pub async fn start() -> Self {
        let fake = Arc::new(Fake::default());
        let names = ["llava:latest", "gpt-oss:20b", "nomic-embed-text:latest"];
        let tags: Vec<Value> = names.iter().map(|name| json!({ "name": name })).collect();
        let running = json!({"models": [{"name": "gpt-oss:20b", "context_length": 8192}]});
        let router = Router::new()
            .route(
                "/api/tags",
                get(async move || Json(json!({ "models": tags }))),
            )
            .route("/api/ps", get(async move || Json(running)))
            .route("/api/show", post(show))
            .route("/api/chat", post(chat))
            .with_state(Arc::clone(&fake));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await });
        Self { url, fake }
    }

    /// The chat requests so far, oldest first.
    pub fn chats(&self) -> Vec<Value> {
        self.fake.chats.lock().unwrap().clone()
    }

    /// Queues the answer to a chat request. Notified when its response is dropped.
    pub fn answer(&self, answer: Answer) -> Arc<Notify> {
        let closed = Arc::new(Notify::new());
        let mut answers = self.fake.answers.lock().unwrap();
        answers.push_back((answer, Arc::clone(&closed)));
        closed
    }
}

async fn show(Json(body): Json<Value>) -> Response {
    let details = json!({"parameter_size": "20.9B", "quantization_level": "MXFP4"});
    match body["model"].as_str().unwrap() {
        "gpt-oss:20b" => Json(json!({
            "capabilities": ["completion", "tools", "thinking"],
            "details": details,
            "thinking": {"values": ["low", "medium", "high"], "default": "medium"},
            "model_info": {"general.architecture": "gptoss", "gptoss.context_length": 131_072},
        }))
        .into_response(),
        "llava:latest" => {
            Json(json!({"capabilities": ["completion", "vision"], "details": details}))
                .into_response()
        }
        "nomic-embed-text:latest" => {
            Json(json!({"capabilities": ["embedding"], "details": details})).into_response()
        }
        model => {
            let error = json!({ "error": format!("model '{model}' not found") });
            (StatusCode::NOT_FOUND, Json(error)).into_response()
        }
    }
}

async fn chat(State(fake): State<Arc<Fake>>, Json(body): Json<Value>) -> Response {
    fake.chats.lock().unwrap().push(body);
    let next = fake.answers.lock().unwrap().pop_front();
    let Some((answer, closed)) = next else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "no answer queued").into_response();
    };
    // Notifies when the response is dropped: the connection closed.
    struct Closed(Arc<Notify>);
    impl Drop for Closed {
        fn drop(&mut self) {
            self.0.notify_one();
        }
    }
    let closed = Closed(closed);
    let first =
        futures_util::stream::once(async move { Ok::<_, Infallible>(Bytes::from(answer.body)) });
    let body = if answer.held {
        Body::from_stream(
            first
                .chain(futures_util::stream::pending())
                .map(move |chunk| {
                    let _ = &closed;
                    chunk
                }),
        )
    } else {
        Body::from_stream(first)
    };
    (answer.status, body).into_response()
}

/// A data dir, removed when dropped.
pub struct Dir(PathBuf);

impl Deref for Dir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The app's state, with no server yet.
pub fn state() -> (AppState, Dir) {
    state_from(None)
}

/// The app's state, answering with the stand-in.
pub async fn state_with(fake: &FakeOllama, context_length: Option<u64>) -> (AppState, Dir) {
    state_from(Some(Settings {
        address: fake.url.clone(),
        context_length,
    }))
}

fn state_from(settings: Option<Settings>) -> (AppState, Dir) {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "provider-ollama-test-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("server.json");
    if let Some(settings) = settings {
        std::fs::write(&path, serde_json::to_vec(&settings).unwrap()).unwrap();
    }
    let state = AppState {
        server: Server::load(path),
        api: Api::new(),
    };
    (state, Dir(dir))
}
