use serde_json::{Value, json};

use super::Client;

const MERGE_REQUEST: &str = "/api/v4/projects/101/merge_requests/1";

async fn commits(client: &Client, path: &str) -> Vec<Value> {
    let answer = client.get(path, "mock-anna").await;
    assert_eq!(answer.status, 200);
    answer.json.as_array().unwrap().clone()
}

#[tokio::test]
async fn a_push_makes_a_new_commit() {
    let client = Client::new();
    let path = format!("{MERGE_REQUEST}/commits");
    let before = commits(&client, &path).await;
    let push = "/mock/projects/101/merge_requests/1/push";
    assert_eq!(client.call("POST", push, "", json!({})).await.status, 201);

    let after = commits(&client, &path).await;
    assert_eq!(after[1..], before);
    let merge_request = client.get(MERGE_REQUEST, "mock-anna").await.json;
    assert_eq!(after[0]["id"], merge_request["sha"]);
    let newest = "/api/v4/projects?order_by=last_activity_at&simple=true";
    assert_eq!(commits(&client, newest).await[0]["id"], 101);
}

#[tokio::test]
async fn a_version_has_the_commits_up_to_it() {
    let client = Client::new();
    let all = commits(&client, &format!("{MERGE_REQUEST}/commits")).await;
    let first = client
        .get(&format!("{MERGE_REQUEST}/versions/101"), "mock-anna")
        .await;
    let of_first = first.json["commits"].as_array().unwrap();
    assert_eq!(*of_first, all[all.len() - of_first.len()..]);
    assert_eq!(first.json["head_commit_sha"], of_first[0]["id"]);
    assert_ne!(first.json["head_commit_sha"], all[0]["id"]);

    let empty = "/api/v4/projects/101/merge_requests/2/commits";
    assert_eq!(commits(&client, empty).await, Vec::<Value>::new());
}
