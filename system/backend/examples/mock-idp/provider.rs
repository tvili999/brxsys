use std::{collections::HashMap, sync::Arc};

use axum::{
    Form, Json, Router,
    extract::{Query, State},
    http::{HeaderMap, StatusCode, header},
    middleware::from_fn_with_state,
    response::{Html, IntoResponse, Redirect, Response},
    routing::{any, get, post},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use jsonwebtoken::get_current_timestamp;
use reqwest::Url;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    Idp,
    arrivals::record,
    claims::{TOKEN_SECONDS, claims},
    codes::Login,
    failures::{Failure, fail_to_answer, spoil},
    people::{PEOPLE, Person},
    random_text,
    settings::{CLIENT_ID, CLIENT_SECRET, Settings},
};

const SCOPES: [&str; 3] = ["openid", "profile", "email"];

type Parameters = HashMap<String, String>;

pub fn router(idp: &Arc<Idp>) -> Router<Arc<Idp>> {
    let own = |path: &str| format!("/application/o/{CLIENT_ID}/{path}");
    let fails_on_demand = from_fn_with_state(idp.clone(), fail_to_answer);
    let is_recorded = from_fn_with_state(idp.clone(), record);
    Router::new()
        .route(&own(".well-known/openid-configuration"), get(discovery))
        .route(&own("jwks/"), get(published_keys))
        .route("/application/o/token/", post(token))
        .route_layer(fails_on_demand)
        .route(
            "/application/o/authorize/",
            get(show_login_page).post(log_in),
        )
        .route("/application/{*unknown}", any(StatusCode::NOT_FOUND))
        .layer(is_recorded)
}

async fn discovery(State(idp): State<Arc<Idp>>) -> Json<Value> {
    let endpoint = |path: &str| format!("{}/application/o/{path}", idp.settings.external_url);
    Json(json!({
        "issuer": idp.settings.issuer(),
        "authorization_endpoint": endpoint("authorize/"),
        "token_endpoint": endpoint("token/"),
        "jwks_uri": format!("{}jwks/", idp.settings.issuer()),
        "response_types_supported": ["code"],
        "response_modes_supported": ["query"],
        "grant_types_supported": ["authorization_code"],
        "id_token_signing_alg_values_supported": ["RS256"],
        "subject_types_supported": ["public"],
        "token_endpoint_auth_methods_supported": ["client_secret_basic"],
        "scopes_supported": SCOPES,
        "request_parameter_supported": false,
        "claims_supported": [
            "sub", "iss", "aud", "exp", "iat", "auth_time", "acr", "amr", "nonce", "email",
            "email_verified", "name", "given_name", "preferred_username", "nickname", "groups",
        ],
        "claims_parameter_supported": false,
        "code_challenge_methods_supported": ["S256"],
    }))
}

async fn published_keys(State(idp): State<Arc<Idp>>) -> Json<Value> {
    Json(idp.keys.published())
}

enum Refusal {
    OnOwnPage(&'static str),
    AtReturnAddress(Url),
}

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        match self {
            Self::OnOwnPage(problem) => (StatusCode::BAD_REQUEST, problem).into_response(),
            Self::AtReturnAddress(url) => Redirect::to(url.as_str()).into_response(),
        }
    }
}

struct LoginRequest {
    return_address: Url,
    parameters: Parameters,
}

impl LoginRequest {
    fn check(settings: &Settings, parameters: Parameters) -> Result<Self, Refusal> {
        let parameter = |name: &str| parameters.get(name).map(String::as_str);
        if parameter("client_id") != Some(CLIENT_ID) {
            return Err(Refusal::OnOwnPage("Unknown client_id"));
        }
        let return_address = parameter("redirect_uri")
            .filter(|address| settings.return_addresses.iter().any(|it| it == address))
            .and_then(|address| Url::parse(address).ok())
            .ok_or(Refusal::OnOwnPage(
                "The redirect_uri isn't one of RETURN_ADDRESSES",
            ))?;
        let problem = if parameter("response_type") != Some("code") {
            Some((
                "unsupported_response_type",
                "The authorization server does not support this response type",
            ))
        } else if parameters.contains_key("code_challenge")
            && parameter("code_challenge_method") != Some("S256")
        {
            Some(("invalid_request", "Unsupported challenge method"))
        } else {
            None
        };
        let request = Self {
            return_address,
            parameters,
        };
        match problem {
            Some((error, description)) => {
                Err(Refusal::AtReturnAddress(request.answer(&[
                    ("error", error),
                    ("error_description", description),
                ])))
            }
            None => Ok(request),
        }
    }

    fn answer(&self, answer: &[(&str, &str)]) -> Url {
        let mut url = self.return_address.clone();
        url.query_pairs_mut()
            .extend_pairs(answer)
            .extend_pairs(self.parameters.get("state").map(|state| ("state", state)));
        url
    }

    fn login(&self, person: &'static Person) -> Login {
        let parameter = |name: &str| self.parameters.get(name).cloned();
        Login {
            person,
            at: get_current_timestamp(),
            return_address: parameter("redirect_uri").unwrap_or_default(),
            scopes: granted_scopes(&parameter("scope").unwrap_or_default()),
            nonce: parameter("nonce"),
            code_challenge: parameter("code_challenge"),
        }
    }
}

fn granted_scopes(asked: &str) -> Vec<&'static str> {
    let asked: Vec<&str> = asked.split_whitespace().collect();
    SCOPES
        .into_iter()
        .filter(|scope| asked.is_empty() || asked.contains(scope))
        .collect()
}

async fn show_login_page(
    State(idp): State<Arc<Idp>>,
    Query(parameters): Query<Parameters>,
) -> Result<Html<String>, Refusal> {
    LoginRequest::check(&idp.settings, parameters)?;
    let buttons = PEOPLE.map(|person| {
        format!(
            "<button name=\"person\" value=\"{}\"><strong>{}</strong> {} <small>{}</small></button>",
            person.username,
            person.username,
            person.name,
            person.groups.join(", "),
        )
    });
    let page = include_str!("page/login.html");
    Ok(Html(page.replace("{people}", &buttons.concat())))
}

#[derive(Deserialize)]
struct Choice {
    person: String,
}

async fn log_in(
    State(idp): State<Arc<Idp>>,
    Query(parameters): Query<Parameters>,
    Form(choice): Form<Choice>,
) -> Result<Redirect, Refusal> {
    let request = LoginRequest::check(&idp.settings, parameters)?;
    let person = Person::find(&choice.person).ok_or(Refusal::OnOwnPage("Unknown person"))?;
    let code = idp.codes.lock().unwrap().issue(request.login(person));
    Ok(Redirect::to(request.answer(&[("code", &code)]).as_str()))
}

enum TokenError {
    InvalidClient,
    InvalidGrant,
}

impl IntoResponse for TokenError {
    fn into_response(self) -> Response {
        let (error, description) = match self {
            Self::InvalidClient => (
                "invalid_client",
                "Client authentication failed (e.g., unknown client, no client authentication \
                 included, or unsupported authentication method)",
            ),
            Self::InvalidGrant => (
                "invalid_grant",
                "The provided authorization grant or refresh token is invalid, expired, revoked, \
                 does not match the redirection URI used in the authorization request, or was \
                 issued to another client",
            ),
        };
        let body = json!({
            "error": error,
            "error_description": description,
            "request_id": random_text(),
        });
        (StatusCode::BAD_REQUEST, uncached(body)).into_response()
    }
}

fn uncached(body: Value) -> impl IntoResponse {
    (
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::PRAGMA, "no-cache"),
        ],
        Json(body),
    )
}

async fn token(
    State(idp): State<Arc<Idp>>,
    headers: HeaderMap,
    Form(parameters): Form<Parameters>,
) -> Result<impl IntoResponse, TokenError> {
    let parameter = |name: &str| parameters.get(name).map(String::as_str);
    if !is_our_client(&headers) {
        return Err(TokenError::InvalidClient);
    }
    if parameter("grant_type") != Some("authorization_code") {
        return Err(TokenError::InvalidGrant);
    }
    let failures = idp.failures.lock().unwrap().clone();
    if failures.contains(&Failure::InvalidGrant) {
        return Err(TokenError::InvalidGrant);
    }
    let now = get_current_timestamp();
    let login = idp
        .codes
        .lock()
        .unwrap()
        .redeem(
            parameter("code").unwrap_or_default(),
            parameter("redirect_uri").unwrap_or_default(),
            parameter("code_verifier"),
            now,
        )
        .ok_or(TokenError::InvalidGrant)?;
    let mut claims = claims(&login, &idp.settings.issuer(), now);
    spoil(&mut claims, &failures);
    let id_token = if failures.contains(&Failure::WrongSignature) {
        idp.keys.sign_wrongly(&claims)
    } else {
        idp.keys.sign(&claims)
    };
    Ok(uncached(json!({
        "access_token": random_text(),
        "token_type": "Bearer",
        "scope": login.scopes.join(" "),
        "expires_in": TOKEN_SECONDS,
        "id_token": id_token,
    })))
}

fn is_our_client(headers: &HeaderMap) -> bool {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok()?.strip_prefix("Basic "))
        .and_then(|encoded| STANDARD.decode(encoded).ok())
        .is_some_and(|sent| sent == format!("{CLIENT_ID}:{CLIENT_SECRET}").as_bytes())
}
