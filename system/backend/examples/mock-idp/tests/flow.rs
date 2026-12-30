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
    let path = format!("/application/o/authorize/?{}", encoded(&login_parameters()));
    let answer = Client::new().get(&path).await;
    assert_eq!(answer.status, StatusCode::OK);
    for username in ["alice", "ben", "cara", "admin", "12345", "zoé.őri"] {
        assert!(answer.text.contains(&format!("value=\"{username}\"")));
    }
}

#[tokio::test]
async fn choosing_a_person_returns_with_a_code_and_the_state() {
    let answer = Client::new().choose("alice", &login_parameters()).await;
    assert_eq!(answer.status, StatusCode::SEE_OTHER);
    assert_eq!(answer.returned("state").unwrap(), "a state & more");
    assert!(answer.returned("code").is_some());
}
