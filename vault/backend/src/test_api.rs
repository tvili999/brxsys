use std::sync::Arc;

use axum::{
    Router,
    body::Body,
    http::{HeaderMap, Request},
};
use serde_json::Value;
use tower::ServiceExt;

use crate::{AppState, store::Store};

pub struct TestApi {
    app: Router,
}

impl TestApi {
    pub fn new(routes: Router<AppState>, store: Arc<Store>) -> Self {
        let app = Router::new().nest("/api", routes).with_state(AppState {
            store: Ok(store),
            own_package: Some("vault".into()),
        });
        Self { app }
    }

    pub async fn call(
        &self,
        caller: &[(&str, &str)],
        method: &str,
        path: &str,
        body: Value,
    ) -> (u16, Value) {
        let (status, _, text) = self.send(caller, method, path, body.to_string()).await;
        let json = serde_json::from_str(&text).unwrap_or(Value::String(text));
        (status, json)
    }

    pub async fn get_text(&self, caller: &[(&str, &str)], path: &str) -> (u16, HeaderMap, String) {
        self.send(caller, "GET", path, String::new()).await
    }

    async fn send(
        &self,
        caller: &[(&str, &str)],
        method: &str,
        path: &str,
        body: String,
    ) -> (u16, HeaderMap, String) {
        let mut request = Request::builder().method(method).uri(path);
        for (name, value) in caller {
            request = request.header(*name, *value);
        }
        let request = request
            .header("content-type", "application/json")
            .body(Body::from(body))
            .unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status().as_u16();
        let headers = response.headers().clone();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (status, headers, String::from_utf8(body.to_vec()).unwrap())
    }
}
