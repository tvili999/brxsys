use super::*;
use super::super::{
    codes::{Codes, Login},
    people::Person,
};

fn assert_refused(answer: &Answer, error: &str) {
    assert_eq!(answer.status, StatusCode::BAD_REQUEST, "{}", answer.text);
    assert_eq!(answer.json()["error"], error);
}

#[tokio::test]
async fn a_code_works_once() {
    let client = Client::new();
    let code = client.code_for("alice").await;
    let first = client.exchange(&token_parameters(&code)).await;
    assert_eq!(first.status, StatusCode::OK);
    assert_eq!(first.headers[header::CACHE_CONTROL], "no-store");
    assert_refused(
        &client.exchange(&token_parameters(&code)).await,
        "invalid_grant",
    );
}

#[test]
fn a_code_works_for_a_minute() {
    let login = Login {
        person: Person::find("alice").unwrap(),
        at: 1000,
        return_address: RETURN_ADDRESS.into(),
        scopes: vec!["openid"],
        nonce: None,
        code_challenge: Some(challenge()),
    };
    let mut codes = Codes::default();
    let code = codes.issue(login);
    let mut redeem = |now| codes.redeem(&code, RETURN_ADDRESS, Some(VERIFIER), now);
    assert!(redeem(1060).is_none());
    assert!(redeem(1059).is_some());
}

#[tokio::test]
async fn a_code_needs_the_verifier_and_the_return_address_of_its_login() {
    let client = Client::new();
    let code = client.code_for("alice").await;
    for (name, value) in [
        ("code_verifier", Some("another-verifier")),
        ("code_verifier", None),
        ("redirect_uri", Some("https://other.example.com/")),
        ("redirect_uri", None),
        ("code", Some("another-code")),
        ("grant_type", Some("password")),
    ] {
        let parameters = changed(token_parameters(&code), name, value);
        assert_refused(&client.exchange(&parameters).await, "invalid_grant");
    }
    let answer = client.exchange(&token_parameters(&code)).await;
    assert_eq!(answer.status, StatusCode::OK);
}

#[tokio::test]
async fn a_verifier_without_a_challenge_is_refused() {
    let client = Client::new();
    let challenge = challenge();
    let parameters = changed(login_parameters(&challenge), "code_challenge", None);
    let code = client.choose("alice", &parameters).await.returned("code");
    let answer = client.exchange(&token_parameters(&code.unwrap())).await;
    assert_refused(&answer, "invalid_grant");
}

#[tokio::test]
async fn only_the_client_with_its_secret_gets_a_token() {
    let client = Client::new();
    let code = client.code_for("alice").await;
    for sent in ["brxsys:wrong", "other:mock-secret", "brxsys", ""] {
        let answer = client.exchange_as(sent, &token_parameters(&code)).await;
        assert_refused(&answer, "invalid_client");
    }
}

#[tokio::test]
async fn nobody_is_sent_to_an_unknown_address() {
    let client = Client::new();
    let challenge = challenge();
    for (name, value) in [
        ("redirect_uri", Some("https://evil.example.com/")),
        (
            "redirect_uri",
            Some("https://brx.example.com/login/callback"),
        ),
        ("redirect_uri", None),
        ("client_id", Some("other")),
    ] {
        let parameters = changed(login_parameters(&challenge), name, value);
        let answer = client.choose("alice", &parameters).await;
        assert_eq!(answer.status, StatusCode::BAD_REQUEST);
        assert!(!answer.headers.contains_key(header::LOCATION));
    }
}

#[tokio::test]
async fn a_login_that_is_not_supported_returns_with_an_error() {
    let client = Client::new();
    let challenge = challenge();
    for (name, value, error) in [
        ("response_type", "token", "unsupported_response_type"),
        ("code_challenge_method", "plain", "invalid_request"),
    ] {
        let parameters = changed(login_parameters(&challenge), name, Some(value));
        let answer = client.choose("alice", &parameters).await;
        assert_eq!(answer.returned("error").unwrap(), error);
        assert_eq!(answer.returned("state").unwrap(), "a state & more");
        assert_eq!(answer.returned("code"), None);
    }
}

#[tokio::test]
async fn someone_unknown_cannot_log_in() {
    let answer = Client::new()
        .choose("mallory", &login_parameters(&challenge()))
        .await;
    assert_eq!(answer.status, StatusCode::BAD_REQUEST);
}
