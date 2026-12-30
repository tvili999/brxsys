#[allow(dead_code)]
#[path = "../../../examples/mock-idp/main.rs"]
mod mock_idp;
mod start;

use std::{sync::Arc, time::Duration};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode, header},
};
use mock_idp::settings::{CLIENT_ID, CLIENT_SECRET, Settings as MockSettings};
use reqwest::Url;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tower::ServiceExt;

use super::{super::Jwt, *};

const ORIGIN_OF_THE_SHELL: &str = "https://brx.example.com";
const SHORT_TIME_LIMIT: Duration = Duration::from_millis(500);
const GROUP: &str = "brx";

struct Answer {
    status: StatusCode,
    cookie: Option<String>,
    body: Value,
}

impl Answer {
    fn failure(&self) -> &str {
        self.body["failure"].as_str().unwrap_or("none")
    }
}

struct World {
    mock: String,
    jwt: Arc<Jwt>,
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
        Self::with_provider_at(mock).await
    }

    async fn with_provider_at(mock: String) -> Self {
        let mut world = Self {
            mock: mock.clone(),
            jwt: Arc::new(Jwt::new(b"test secret")),
            router: Router::new(),
        };
        world.restart_with(Some(settings_for(&mock, Some(GROUP))));
        world
    }

    fn restart_with(&mut self, settings: Option<Settings>) {
        let provider = settings.map(|it| Provider::new(it, SHORT_TIME_LIMIT).unwrap());
        let oidc = Oidc::new(Arc::clone(&self.jwt), provider);
        self.router = router().with_state(oidc);
    }

    async fn send(&self, request: Request<Body>) -> Answer {
        let response = self.router.clone().oneshot(request).await.unwrap();
        let (parts, body) = response.into_parts();
        let body = to_bytes(body, usize::MAX).await.unwrap();
        let cookie = parts.headers.get(header::SET_COOKIE);
        Answer {
            status: parts.status,
            cookie: cookie.map(|cookie| cookie.to_str().unwrap().to_owned()),
            body: serde_json::from_slice(&body).unwrap_or_default(),
        }
    }

    async fn start(&self) -> Answer {
        let request = Request::post("/oidc/login").header(header::ORIGIN, ORIGIN_OF_THE_SHELL);
        self.send(request.body(Body::empty()).unwrap()).await
    }

    async fn switch_on(&self, failure: &str) {
        let address = format!("{}/mock/failures/{failure}", self.mock);
        let answer = reqwest::Client::new().put(address).send().await.unwrap();
        assert_eq!(answer.status(), StatusCode::NO_CONTENT);
    }
}

fn parameter(url: &str, name: &str) -> Option<String> {
    let url = Url::parse(url).unwrap();
    let mut pairs = url.query_pairs();
    pairs.find_map(|(key, value)| (key == name).then(|| value.into_owned()))
}
