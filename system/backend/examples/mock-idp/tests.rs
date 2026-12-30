mod flow;
mod refusals;
mod settings;

use std::sync::Arc;

use axum::{
    body::{Body, to_bytes},
    http::{HeaderMap, Request, StatusCode, header},
};
use reqwest::Url;
use serde_json::Value;
use tower::ServiceExt;

use crate::{Idp, app, settings::Settings};

const RETURN_ADDRESS: &str = "https://brx.example.com/login/callback?from=idp";
const ISSUER: &str = "http://localhost:8930/application/o/brxsys/";
const CHALLENGE: &str = "3JlG4RSW3gNb1yPJSmy0c4vXlZ6bJ5cJ4mXW1mT5v0Q";

struct Client(Arc<Idp>);

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    text: String,
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap()
    }

    fn returned(&self, name: &str) -> Option<String> {
        let url = Url::parse(self.headers[header::LOCATION].to_str().unwrap()).unwrap();
        assert!(url.as_str().starts_with(RETURN_ADDRESS), "{url}");
        let mut pairs = url.query_pairs();
        pairs.find_map(|(key, value)| (key == name).then(|| value.into_owned()))
    }
}

fn encoded(parameters: &[(&str, &str)]) -> String {
    let url = Url::parse_with_params("http://localhost", parameters).unwrap();
    url.query().unwrap_or_default().to_owned()
}

fn changed<'a>(
    mut parameters: Vec<(&'a str, &'a str)>,
    name: &str,
    value: Option<&'a str>,
) -> Vec<(&'a str, &'a str)> {
    let at = parameters.iter().position(|(key, _)| *key == name).unwrap();
    match value {
        Some(value) => parameters[at].1 = value,
        None => drop(parameters.remove(at)),
    }
    parameters
}

impl Client {
    fn new() -> Self {
        let settings = Settings::read(|name| match name {
            "RETURN_ADDRESSES" => Some(format!("https://other.example.com/, {RETURN_ADDRESS}")),
            _ => None,
        });
        Self(Idp::new(settings.unwrap()))
    }

    async fn send(&self, request: Request<Body>) -> Answer {
        let answer = app(self.0.clone()).oneshot(request).await.unwrap();
        let (parts, body) = answer.into_parts();
        let body = to_bytes(body, usize::MAX).await.unwrap();
        Answer {
            status: parts.status,
            headers: parts.headers,
            text: String::from_utf8(body.to_vec()).unwrap(),
        }
    }

    async fn get(&self, path: &str) -> Answer {
        self.send(Request::get(path).body(Body::empty()).unwrap())
            .await
    }

    async fn choose(&self, person: &str, parameters: &[(&str, &str)]) -> Answer {
        let path = format!("/application/o/authorize/?{}", encoded(parameters));
        let request = Request::post(path)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(encoded(&[("person", person)]).into());
        self.send(request.unwrap()).await
    }
}

fn login_parameters() -> Vec<(&'static str, &'static str)> {
    vec![
        ("response_type", "code"),
        ("client_id", "brxsys"),
        ("redirect_uri", RETURN_ADDRESS),
        ("scope", "openid profile email"),
        ("state", "a state & more"),
        ("nonce", "a-nonce"),
        ("code_challenge", CHALLENGE),
        ("code_challenge_method", "S256"),
    ]
}
