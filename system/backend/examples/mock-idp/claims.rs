use serde_json::{Value, json};

use crate::{codes::Login, random_text, settings::CLIENT_ID};

pub const TOKEN_SECONDS: u64 = 3600;

pub fn claims(login: &Login, issuer: &str, now: u64) -> Value {
    let person = login.person;
    let mut claims = json!({
        "iss": issuer,
        "sub": person.sub(),
        "aud": CLIENT_ID,
        "exp": now + TOKEN_SECONDS,
        "iat": now,
        "auth_time": login.at,
        "acr": "goauthentik.io/providers/oauth2/default",
        "amr": ["pwd"],
        "jti": random_text(),
        "sid": random_text(),
    });
    if let Some(nonce) = &login.nonce {
        claims["nonce"] = json!(nonce);
    }
    if login.scopes.contains(&"email") {
        claims["email"] = json!(person.email);
        claims["email_verified"] = json!(false);
    }
    if login.scopes.contains(&"profile") {
        claims["name"] = json!(person.name);
        claims["given_name"] = json!(person.name);
        claims["preferred_username"] = json!(person.username);
        claims["nickname"] = json!(person.username);
        claims["groups"] = json!(person.groups);
    }
    claims
}
