use serde_json::{Value, json};

use super::Client;

#[tokio::test]
async fn it_is_served_also_under_a_path() {
    for (url, paths) in [
        ("http://localhost:8929", &["/", "/page.js", "/page.css"][..]),
        (
            "http://localhost:8929/gitlab",
            &["/gitlab", "/gitlab/", "/gitlab/page.js"],
        ),
    ] {
        let client = Client::at(url);
        for path in paths {
            assert_eq!(client.get(path, "").await.status, 200, "{path}");
        }
    }
    assert_eq!(Client::new().get("/nothing", "").await.status, 404);
}

#[tokio::test]
async fn where_tokens_are_made_leads_to_it() {
    let client = Client::at("http://localhost:8929/gitlab");
    let path = "/gitlab/-/user_settings/personal_access_tokens?name=x";
    let answer = client.get(path, "").await;
    assert_eq!(answer.status, 303);
    assert_eq!(answer.header("location"), "/gitlab/#/users");
}

#[tokio::test]
async fn the_state_changes_with_a_comment() {
    let client = Client::new();
    let before = client.get("/mock/state", "").await.json;
    let api = "/api/v4/projects/101/merge_requests/1/discussions";
    client
        .call("POST", api, "mock-ben", json!({ "body": "Hi" }))
        .await;
    let after = client.get("/mock/state", "").await.json;
    assert_ne!(before["revision"], after["revision"]);
    let threads = |state: &Value| {
        let shop = &state["projects"][0]["merge_requests"][0];
        shop["threads"].as_u64().unwrap()
    };
    assert_eq!(threads(&after), threads(&before) + 1);
}
