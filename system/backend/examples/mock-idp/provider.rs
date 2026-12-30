use std::sync::Arc;

use axum::{Json, Router, extract::State, routing::get};
use serde_json::{Value, json};

use crate::{Idp, settings::CLIENT_ID};

const SCOPES: [&str; 3] = ["openid", "profile", "email"];

pub fn router() -> Router<Arc<Idp>> {
    let own = |path: &str| format!("/application/o/{CLIENT_ID}/{path}");
    Router::new()
        .route(&own(".well-known/openid-configuration"), get(discovery))
        .route(&own("jwks/"), get(published_keys))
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
