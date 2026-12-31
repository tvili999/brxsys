mod control;
mod failures;
mod flow;
mod page;
mod refusals;
mod settings;

use std::sync::Arc;

use axum::{
    body::{Body, to_bytes},
    http::{HeaderMap, Request, StatusCode, header},
};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header, jwk::JwkSet};
use reqwest::Url;
use serde_json::Value;
use tower::ServiceExt;

use super::{Idp, app, codes::challenge_of, settings::Settings};

const RETURN_ADDRESS: &str = "https://brx.example.com/login/callback?from=idp";
const ISSUER: &str = "http://localhost:8930/application/o/brxsys/";
const VERIFIER: &str = "a-verifier-that-only-the-client-knows";
const NONCE: &str = "a-nonce";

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

    async fn control(&self, method: &str, path: &str) -> StatusCode {
        let request = Request::builder().method(method).uri(path);
        self.send(request.body(Body::empty()).unwrap()).await.status
    }

    async fn switch_on(&self, failure: &str) {
        let path = format!("/mock/failures/{failure}");
        assert_eq!(self.control("PUT", &path).await, StatusCode::NO_CONTENT);
    }

    async fn choose(&self, person: &str, parameters: &[(&str, &str)]) -> Answer {
        let path = format!("/application/o/authorize/?{}", encoded(parameters));
        let request = Request::post(path)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(encoded(&[("person", person)]).into());
        self.send(request.unwrap()).await
    }

    async fn code_for(&self, person: &str) -> String {
        let answer = self.choose(person, &login_parameters(&challenge())).await;
        answer.returned("code").unwrap()
    }

    async fn exchange_as(&self, client: &str, parameters: &[(&str, &str)]) -> Answer {
        use base64::{Engine, engine::general_purpose::STANDARD};
        let request = Request::post("/application/o/token/")
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(
                header::AUTHORIZATION,
                format!("Basic {}", STANDARD.encode(client)),
            )
            .body(encoded(parameters).into());
        self.send(request.unwrap()).await
    }

    async fn exchange(&self, parameters: &[(&str, &str)]) -> Answer {
        self.exchange_as("brxsys:mock-secret", parameters).await
    }

    async fn id_token_of(&self, person: &str) -> String {
        let code = self.code_for(person).await;
        let answer = self.exchange(&token_parameters(&code)).await;
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.text);
        answer.json()["id_token"].as_str().unwrap().to_owned()
    }

    async fn verify(&self, id_token: &str) -> jsonwebtoken::errors::Result<Value> {
        let keys = self.get("/application/o/brxsys/jwks/").await.json();
        let keys: JwkSet = serde_json::from_value(keys).unwrap();
        let id = decode_header(id_token)?.kid.unwrap();
        let mut validation = Validation::new(Algorithm::RS256);
        validation.set_audience(&["brxsys"]);
        validation.set_issuer(&[ISSUER]);
        let key = DecodingKey::from_jwk(keys.find(&id).unwrap())?;
        Ok(decode(id_token, &key, &validation)?.claims)
    }
}

fn challenge() -> String {
    challenge_of(VERIFIER)
}

fn login_parameters(challenge: &str) -> Vec<(&str, &str)> {
    vec![
        ("response_type", "code"),
        ("client_id", "brxsys"),
        ("redirect_uri", RETURN_ADDRESS),
        ("scope", "openid profile email"),
        ("state", "a state & more"),
        ("nonce", NONCE),
        ("code_challenge", challenge),
        ("code_challenge_method", "S256"),
    ]
}

fn token_parameters(code: &str) -> Vec<(&str, &str)> {
    vec![
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", RETURN_ADDRESS),
        ("code_verifier", VERIFIER),
    ]
}
