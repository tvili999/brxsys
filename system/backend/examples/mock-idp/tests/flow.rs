use jsonwebtoken::{DecodingKey, jwk::JwkSet};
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
async fn the_published_key_can_verify_signatures() {
    let keys = Client::new().get("/application/o/brxsys/jwks/").await;
    let keys: JwkSet = serde_json::from_value(keys.json()).unwrap();
    assert!(DecodingKey::from_jwk(&keys.keys[0]).is_ok());
}
