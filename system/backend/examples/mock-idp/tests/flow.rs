use serde_json::json;

use super::*;

#[tokio::test]
async fn discovery_leads_to_the_endpoints() {
    let answer = Client::new()
        .get("/application/o/brxsys/.well-known/openid-configuration")
        .await
        .json();
    assert_eq!(answer["issuer"], ISSUER);
    assert_eq!(
        answer["authorization_endpoint"],
        "http://localhost:8930/application/o/authorize/"
    );
    assert_eq!(
        answer["token_endpoint"],
        "http://localhost:8930/application/o/token/"
    );
    assert_eq!(answer["jwks_uri"], format!("{ISSUER}jwks/"));
    assert_eq!(answer["code_challenge_methods_supported"], json!(["S256"]));
}

#[tokio::test]
async fn the_login_page_offers_everyone() {
    let path = format!(
        "/application/o/authorize/?{}",
        encoded(&login_parameters(&challenge()))
    );
    let answer = Client::new().get(&path).await;
    assert_eq!(answer.status, StatusCode::OK);
    for username in ["alice", "ben", "cara", "admin", "12345", "zoé.őri"] {
        assert!(answer.text.contains(&format!("value=\"{username}\"")));
    }
}

#[tokio::test]
async fn choosing_a_person_returns_with_a_code_and_the_state() {
    let answer = Client::new()
        .choose("alice", &login_parameters(&challenge()))
        .await;
    assert_eq!(answer.status, StatusCode::SEE_OTHER);
    assert_eq!(answer.returned("state").unwrap(), "a state & more");
    assert!(answer.returned("code").is_some());
}

#[tokio::test]
async fn the_id_token_has_the_claims_that_authentik_sends() {
    let client = Client::new();
    let claims = client
        .verify(&client.id_token_of("zoé.őri").await)
        .await
        .unwrap();
    for (name, value) in [
        ("iss", json!(ISSUER)),
        ("aud", json!("brxsys")),
        ("nonce", json!(NONCE)),
        ("preferred_username", json!("zoé.őri")),
        ("name", json!("Zoé Őri")),
        ("email", json!("zoe@example.com")),
        ("email_verified", json!(false)),
        ("groups", json!(["brx"])),
    ] {
        assert_eq!(claims[name], value, "{name}");
    }
    assert_eq!(
        claims["exp"].as_u64().unwrap() - claims["iat"].as_u64().unwrap(),
        3600
    );
}

#[tokio::test]
async fn one_person_is_outside_the_group() {
    let client = Client::new();
    let claims = client.verify(&client.id_token_of("cara").await).await;
    assert_eq!(claims.unwrap()["groups"], json!(["staff"]));
}

#[tokio::test]
async fn a_person_keeps_their_sub_after_a_restart() {
    let mut subs = Vec::new();
    for person in ["alice", "alice", "ben"] {
        let restarted = Client::new();
        let id_token = restarted.id_token_of(person).await;
        subs.push(restarted.verify(&id_token).await.unwrap()["sub"].clone());
    }
    assert_eq!(subs[0], subs[1]);
    assert_ne!(subs[0], subs[2]);
}

#[tokio::test]
async fn only_the_claims_of_the_asked_scopes_are_sent() {
    let client = Client::new();
    let challenge = challenge();
    let parameters = changed(login_parameters(&challenge), "scope", Some("openid email"));
    let code = client.choose("alice", &parameters).await.returned("code");
    let answer = client.exchange(&token_parameters(&code.unwrap())).await;
    let answer = answer.json();
    let claims = client.verify(answer["id_token"].as_str().unwrap()).await;
    let claims = claims.unwrap();
    assert_eq!(answer["scope"], "openid email");
    assert_eq!(claims["email"], "alice@example.com");
    assert!(claims.get("groups").is_none());
}
