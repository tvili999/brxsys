use serde_json::json;

use super::Client;

const SHOP: &str = "/api/v4/projects/example%2Fplatform%2Fweb%2Fshop/merge_requests";

#[tokio::test]
async fn a_merge_request_is_found_by_path_and_by_id() {
    let client = Client::new();
    let by_path = client.get(&format!("{SHOP}/1"), "mock-anna").await;
    assert_eq!(by_path.status, 200);
    assert_eq!(
        by_path.json["title"],
        "Show the delivery date in the basket"
    );
    assert_eq!(
        by_path.json["web_url"],
        "http://localhost:8929/example/platform/web/shop/-/merge_requests/1"
    );
    assert_eq!(by_path.json["diff_refs"]["head_sha"], by_path.json["sha"]);
    let by_id = client
        .get("/api/v4/projects/101/merge_requests/1", "mock-anna-read")
        .await;
    assert_eq!(by_id.json["id"], by_path.json["id"]);
}

#[tokio::test]
async fn whats_not_there_or_not_visible_is_a_404() {
    let client = Client::new();
    let hidden = client.get(&format!("{SHOP}/1"), "mock-cara").await;
    assert_eq!(hidden.status, 404);
    assert_eq!(hidden.json, json!({ "message": "404 Project Not Found" }));
    let anonymous = client.get(&format!("{SHOP}/1"), "").await;
    assert_eq!(anonymous.json, hidden.json);
    let missing = client.get(&format!("{SHOP}/99"), "mock-anna").await;
    assert_eq!(missing.status, 404);
    assert_eq!(missing.json, json!({ "message": "404 Not found" }));
    let invalid = client.get(&format!("{SHOP}/one"), "mock-anna").await;
    assert_eq!(invalid.status, 400);

    let public = "/api/v4/projects/example%2Fhandbook/merge_requests/1";
    assert_eq!(client.get(public, "").await.status, 200);
    assert_eq!(client.get(public, "mock-cara").await.status, 200);
}

#[tokio::test]
async fn a_token_that_only_reads_the_user_cant_read_it() {
    let client = Client::new();
    let answer = client.get(&format!("{SHOP}/1"), "mock-anna-user").await;
    assert_eq!(answer.status, 403);
    assert_eq!(answer.json["error"], "insufficient_scope");
    assert_eq!(answer.json["scope"], "api read_api");
}
