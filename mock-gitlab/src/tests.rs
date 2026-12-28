//! Tests of the mock through its API, as a client sees it.

mod routes;

use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
};
use serde_json::Value;
use tower::ServiceExt;

use crate::{DEFAULT_URL, Mock, Shared, app};

struct Client {
    mock: Shared,
}

struct Answer {
    status: StatusCode,
    /// `Null` when it isn't JSON.
    json: Value,
}

impl Client {
    fn new() -> Self {
        Self::at(DEFAULT_URL)
    }

    fn at(url: &str) -> Self {
        Self {
            mock: Mock::new(url),
        }
    }

    async fn send(&self, request: Request<Body>) -> Answer {
        let response = app(self.mock.clone()).oneshot(request).await.unwrap();
        let (parts, body) = response.into_parts();
        let bytes = to_bytes(body, usize::MAX).await.unwrap();
        Answer {
            status: parts.status,
            json: serde_json::from_slice(&bytes).unwrap_or_default(),
        }
    }

    /// Calls with a JSON body, or without any when it's `Null`. An empty token isn't sent.
    async fn call(&self, method: &str, path: &str, token: &str, body: Value) -> Answer {
        let mut request = Request::builder().method(method).uri(path);
        if !token.is_empty() {
            request = request.header("PRIVATE-TOKEN", token);
        }
        let body = if body.is_null() {
            Body::empty()
        } else {
            request = request.header(header::CONTENT_TYPE, "application/json");
            Body::from(body.to_string())
        };
        self.send(request.body(body).unwrap()).await
    }

    async fn get(&self, path: &str, token: &str) -> Answer {
        self.call("GET", path, token, Value::Null).await
    }
}
