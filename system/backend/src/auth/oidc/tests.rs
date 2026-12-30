#[allow(dead_code)]
#[path = "../../../examples/mock-idp/main.rs"]
mod mock_idp;
mod start;

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use mock_idp::settings::{CLIENT_ID, CLIENT_SECRET, Settings as MockSettings};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tower::ServiceExt;

use super::*;

const ORIGIN_OF_THE_SHELL: &str = "https://brx.example.com";
const GROUP: &str = "brx";

struct Answer {
    status: StatusCode,
    body: Value,
}

struct World {
    router: Router,
}

fn settings_for(mock: &str, group: Option<&str>) -> Settings {
    Settings {
        issuer: format!("{mock}/application/o/{CLIENT_ID}/"),
        client_id: CLIENT_ID.into(),
        client_secret: CLIENT_SECRET.into(),
        name: "Mock".into(),
        group: group.map(str::to_owned),
    }
}

impl World {
    async fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mock = format!("http://{}", listener.local_addr().unwrap());
        let settings = MockSettings::read(|name| match name {
            "EXTERNAL_URL" => Some(mock.clone()),
            "RETURN_ADDRESSES" => Some(format!("{ORIGIN_OF_THE_SHELL}/login/callback")),
            _ => None,
        });
        tokio::spawn(mock_idp::serve(listener, settings.unwrap()));
        let mut world = Self {
            router: Router::new(),
        };
        world.restart_with(Some(settings_for(&mock, Some(GROUP))));
        world
    }

    fn restart_with(&mut self, settings: Option<Settings>) {
        self.router = router().with_state(Oidc::new(settings));
    }

    async fn send(&self, request: Request<Body>) -> Answer {
        let response = self.router.clone().oneshot(request).await.unwrap();
        let (parts, body) = response.into_parts();
        let body = to_bytes(body, usize::MAX).await.unwrap();
        Answer {
            status: parts.status,
            body: serde_json::from_slice(&body).unwrap_or_default(),
        }
    }
}
