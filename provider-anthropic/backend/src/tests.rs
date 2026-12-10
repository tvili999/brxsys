//! For the tests: a stand-in for the Anthropic API on a local port, and the app's state with it.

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
    http::{HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio::sync::Notify;
use tower::ServiceExt;

use crate::{AppState, account::Account, anthropic::Api, thinking::Kept};

/// The key the stand-in takes.
const GOOD_KEY: &str = "sk-ant-good";

/// A request the stand-in got.
#[derive(Clone, Debug)]
pub struct Seen {
    /// With the query.
    pub path: String,
    pub key: String,
    pub version: String,
    pub body: Value,
}

/// What the stand-in answers a Messages API request with.
pub struct Answer {
    status: StatusCode,
    content_type: &'static str,
    body: String,
    /// Whether the response stays open after the body, as if the answer went on.
    held: bool,
}

impl Answer {
    /// A 200 with these server-sent events.
    pub fn stream(events: &str) -> Self {
        Self {
            status: StatusCode::OK,
            content_type: "text/event-stream",
            body: events.to_owned(),
            held: false,
        }
    }

    /// An error response in the API's shape.
    pub fn error(status: u16, kind: &str, message: &str) -> Self {
        let body = json!({"type": "error", "error": {"type": kind, "message": message}, "request_id": "req_1"});
        Self {
            status: StatusCode::from_u16(status).unwrap(),
            content_type: "application/json",
            body: body.to_string(),
            held: false,
        }
    }

    pub fn held(self) -> Self {
        Self { held: true, ..self }
    }
}

#[derive(Default)]
struct Fake {
    seen: Mutex<Vec<Seen>>,
    answers: Mutex<VecDeque<(Answer, Arc<Notify>)>>,
}

pub struct FakeApi {
    pub url: String,
    fake: Arc<Fake>,
}

impl FakeApi {
    pub async fn start() -> Self {
        let fake = Arc::new(Fake::default());
        let router = Router::new()
            .route("/v1/models", get(models))
            .route("/v1/messages", post(messages))
            .with_state(Arc::clone(&fake));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await });
        Self { url, fake }
    }

    /// The requests so far, oldest first.
    pub fn requests(&self) -> Vec<Seen> {
        self.fake.seen.lock().unwrap().clone()
    }

    /// Queues the answer to a Messages API request. Notified when its response is dropped.
    pub fn answer(&self, answer: Answer) -> Arc<Notify> {
        let closed = Arc::new(Notify::new());
        let mut answers = self.fake.answers.lock().unwrap();
        answers.push_back((answer, Arc::clone(&closed)));
        closed
    }

    /// Sets the provider's key on its settings route, as the user does, and forgets the check.
    pub async fn set_key(&self, state: &AppState, key: &str) {
        let request = axum::http::Request::put("/account")
            .header("x-brxsys-user", "1")
            .header("content-type", "application/json")
            .body(Body::from(json!({ "key": key }).to_string()))
            .unwrap();
        let response = crate::account::router()
            .with_state(state.clone())
            .oneshot(request)
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        self.fake.seen.lock().unwrap().clear();
    }
}

fn seen(fake: &Fake, uri: &Uri, headers: &HeaderMap, body: Value) {
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned()
    };
    fake.seen.lock().unwrap().push(Seen {
        path: uri.to_string(),
        key: header("x-api-key"),
        version: header("anthropic-version"),
        body,
    });
}

async fn models(State(fake): State<Arc<Fake>>, uri: Uri, headers: HeaderMap) -> Response {
    seen(&fake, &uri, &headers, Value::Null);
    if headers.get("x-api-key").is_some_and(|key| key == GOOD_KEY) {
        Json(json!({"data": [], "has_more": false})).into_response()
    } else {
        let error = Answer::error(401, "authentication_error", "invalid x-api-key");
        (error.status, error.body).into_response()
    }
}

async fn messages(
    State(fake): State<Arc<Fake>>,
    uri: Uri,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    seen(&fake, &uri, &headers, body);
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
    (answer.status, [("content-type", answer.content_type)], body).into_response()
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

/// The app's state, with no key yet, calling the API at `url`.
pub fn state(url: &str) -> (AppState, Dir) {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "provider-anthropic-test-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let api = Api::new(url);
    let state = AppState {
        account: Account::load(dir.join("anthropic-key"), Arc::clone(&api)),
        api,
        thinking: Kept::new(),
    };
    (state, Dir(dir))
}
