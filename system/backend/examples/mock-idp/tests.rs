mod flow;
mod settings;

use std::sync::Arc;

use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use serde_json::Value;
use tower::ServiceExt;

use crate::{Idp, app, settings::Settings};

const ISSUER: &str = "http://localhost:8930/application/o/brxsys/";

struct Client(Arc<Idp>);

struct Answer {
    text: String,
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap()
    }
}

impl Client {
    fn new() -> Self {
        Self(Idp::new(Settings::read(|_| None).unwrap()))
    }

    async fn send(&self, request: Request<Body>) -> Answer {
        let answer = app(self.0.clone()).oneshot(request).await.unwrap();
        let body = to_bytes(answer.into_body(), usize::MAX).await.unwrap();
        Answer {
            text: String::from_utf8(body.to_vec()).unwrap(),
        }
    }

    async fn get(&self, path: &str) -> Answer {
        self.send(Request::get(path).body(Body::empty()).unwrap())
            .await
    }
}
