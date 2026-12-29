use serde_json::json;

use super::Client;

#[tokio::test]
async fn unknown_routes_answer_in_gitlabs_form() {
    let client = Client::new();
    let missing = client.get("/api/v4/nothing", "mock-anna").await;
    assert_eq!(missing.status, 404);
    assert_eq!(missing.json, json!({ "error": "404 Not Found" }));
    let method = client
        .call("DELETE", "/api/v4/version", "mock-anna", json!(null))
        .await;
    assert_eq!(method.status, 405);
    assert_eq!(method.json, json!({ "error": "405 Not Allowed" }));
}

#[tokio::test]
async fn it_can_be_under_a_path() {
    let client = Client::at("http://localhost:8929/gitlab/");
    let version = client.get("/gitlab/api/v4/version", "mock-anna").await;
    assert_eq!(version.status, 200);
    assert_eq!(client.get("/api/v4/version", "mock-anna").await.status, 404);
}
