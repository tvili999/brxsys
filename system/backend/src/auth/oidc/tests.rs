#[allow(dead_code)]
#[path = "../../../examples/mock-idp/main.rs"]
mod mock_idp;
mod refusals;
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

struct Return {
    cookie: String,
    code: String,
    state: String,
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

    async fn choose(&self, person: &str, started: &Answer) -> Return {
        assert_eq!(started.status, StatusCode::OK, "{}", started.body);
        let client = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none());
        let answer = client
            .build()
            .unwrap()
            .post(started.body["url"].as_str().unwrap())
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(format!("person={person}"))
            .send()
            .await
            .unwrap();
        let address = answer.headers()[header::LOCATION].to_str().unwrap();
        let cookie = started.cookie.as_ref().unwrap();
        Return {
            cookie: cookie.split_once(';').unwrap().0.to_owned(),
            code: parameter(address, "code").unwrap(),
            state: parameter(address, "state").unwrap(),
        }
    }

    async fn finish(&self, returned: &Return) -> Answer {
        let body = json!({ "code": returned.code, "state": returned.state });
        let request = Request::post("/oidc/finish")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::COOKIE, format!("other=1; {}", returned.cookie));
        self.send(request.body(body.to_string().into()).unwrap())
            .await
    }

    async fn log_in(&self, person: &str) -> Answer {
        let returned = self.choose(person, &self.start().await).await;
        self.finish(&returned).await
    }

    async fn switch(&self, method: reqwest::Method, failure: &str) {
        let address = format!("{}/mock/failures/{failure}", self.mock);
        let request = reqwest::Client::new().request(method, address);
        let answer = request.send().await.unwrap();
        assert_eq!(answer.status(), StatusCode::NO_CONTENT);
    }

    async fn switch_on(&self, failure: &str) {
        self.switch(reqwest::Method::PUT, failure).await;
    }

    async fn switch_off(&self, failure: &str) {
        self.switch(reqwest::Method::DELETE, failure).await;
    }
}

fn parameter(url: &str, name: &str) -> Option<String> {
    let url = Url::parse(url).unwrap();
    let mut pairs = url.query_pairs();
    pairs.find_map(|(key, value)| (key == name).then(|| value.into_owned()))
}
