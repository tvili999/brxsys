use std::time::Duration;

use jsonwebtoken::{dangerous::insecure_decode, errors::ErrorKind};
use tokio::time::{Instant, timeout};

use super::*;

const ENDPOINTS: [&str; 2] = [
    "/application/o/brxsys/.well-known/openid-configuration",
    "/application/o/brxsys/jwks/",
];

async fn claims_with(failure: &str) -> Value {
    let client = Client::new();
    client.switch_on(failure).await;
    let id_token = client.id_token_of("alice").await;
    insecure_decode(&id_token).unwrap().claims
}

async fn refusal_with(failure: &str) -> ErrorKind {
    let client = Client::new();
    client.switch_on(failure).await;
    let id_token = client.id_token_of("alice").await;
    client.verify(&id_token).await.unwrap_err().into_kind()
}

#[tokio::test(start_paused = true)]
async fn without_an_answer_everyone_waits_forever() {
    let client = Client::new();
    let code = client.code_for("alice").await;
    client.switch_on("no_answer").await;
    let a_day = Duration::from_secs(24 * 60 * 60);
    for path in ENDPOINTS {
        assert!(timeout(a_day, client.get(path)).await.is_err());
    }
    let parameters = token_parameters(&code);
    let exchange = client.exchange(&parameters);
    assert!(timeout(a_day, exchange).await.is_err());
}

#[tokio::test(start_paused = true)]
async fn a_late_answer_is_right() {
    let client = Client::new();
    client.switch_on("late_answer").await;
    let code = client.code_for("alice").await;
    let asked = Instant::now();
    let answer = client.exchange(&token_parameters(&code)).await;
    assert_eq!(asked.elapsed().as_secs(), 5);
    assert_eq!(answer.status, StatusCode::OK);
}

#[tokio::test]
async fn the_login_page_still_works_when_the_other_endpoints_fail() {
    let client = Client::new();
    client.switch_on("server_error").await;
    let code = client.code_for("alice").await;
    for path in ENDPOINTS {
        let answer = client.get(path).await;
        assert_eq!(answer.status, StatusCode::INTERNAL_SERVER_ERROR);
    }
    let answer = client.exchange(&token_parameters(&code)).await;
    assert_eq!(answer.status, StatusCode::INTERNAL_SERVER_ERROR);
}

#[tokio::test]
async fn a_right_code_is_refused() {
    let client = Client::new();
    client.switch_on("invalid_grant").await;
    let code = client.code_for("alice").await;
    let answer = client.exchange(&token_parameters(&code)).await;
    assert_eq!(answer.status, StatusCode::BAD_REQUEST);
    assert_eq!(answer.json()["error"], "invalid_grant");
}

#[tokio::test]
async fn checking_the_token_finds_what_is_wrong() {
    for (failure, kind) in [
        ("wrong_signature", ErrorKind::InvalidSignature),
        ("wrong_issuer", ErrorKind::InvalidIssuer),
        ("wrong_audience", ErrorKind::InvalidAudience),
        ("expired_token", ErrorKind::ExpiredSignature),
    ] {
        assert_eq!(refusal_with(failure).await, kind, "{failure}");
    }
}

#[tokio::test]
async fn the_nonce_is_another_one() {
    let claims = claims_with("wrong_nonce").await;
    assert!(claims["nonce"].is_string());
    assert_ne!(claims["nonce"], NONCE);
}

#[tokio::test]
async fn the_groups_are_missing() {
    let claims = claims_with("missing_groups").await;
    assert_eq!(claims["preferred_username"], "alice");
    assert!(claims.get("groups").is_none());
}
