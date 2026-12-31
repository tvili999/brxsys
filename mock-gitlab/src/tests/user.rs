use axum::{body::Body, http::Request};
use serde_json::json;

use super::Client;

#[tokio::test]
async fn a_token_is_taken_from_each_place() {
    let client = Client::new();
    let user = client.get("/api/v4/user", "mock-anna").await;
    assert_eq!(user.status, 200);
    assert_eq!(user.json["username"], "anna");
    assert_eq!(user.json["web_url"], "http://localhost:8929/anna");

    let query = client.get("/api/v4/user?private_token=mock-ben", "").await;
    assert_eq!(query.json["username"], "ben");

    let bearer = Request::get("/api/v4/user").header("Authorization", "Bearer mock-cara");
    let bearer = client.send(bearer.body(Body::empty()).unwrap()).await;
    assert_eq!(bearer.json["username"], "cara");
}

#[tokio::test]
async fn bad_tokens_are_refused_as_gitlab_does() {
    let client = Client::new();
    for token in ["", "nonsense"] {
        for path in ["/api/v4/user", "/api/v4/version"] {
            let answer = client.get(path, token).await;
            assert_eq!(answer.status, 401);
            assert_eq!(answer.json, json!({ "message": "401 Unauthorized" }));
        }
    }
    for (token, why) in [
        ("mock-anna-expired", "Token is expired."),
        ("mock-anna-revoked", "Token was revoked."),
    ] {
        let answer = client.get("/api/v4/user", token).await;
        assert_eq!(answer.status, 401);
        assert_eq!(answer.json["error"], "invalid_token");
        let description = answer.json["error_description"].as_str().unwrap();
        assert!(description.starts_with(why), "{description}");
        assert!(answer.header("www-authenticate").contains("invalid_token"));
    }
}

#[tokio::test]
async fn every_scope_reads_the_user_and_the_token() {
    let client = Client::new();
    for (token, scope) in [
        ("mock-anna", "api"),
        ("mock-anna-read", "read_api"),
        ("mock-anna-user", "read_user"),
    ] {
        assert_eq!(client.get("/api/v4/user", token).await.status, 200);
        let version = client.get("/api/v4/version", token).await;
        assert!(version.json["version"].is_string());
        let own = client
            .get("/api/v4/personal_access_tokens/self", token)
            .await;
        assert_eq!(own.json["scopes"], json!([scope]));
        assert_eq!(own.json["user_id"], 11);
        assert_eq!(own.json["expires_at"].as_str().unwrap().len(), 10);
    }
}
