use serde_json::{Value, json};

use super::Client;

async fn put(client: &Client, project: u64, iid: u64, situation: Value) {
    let path = format!("/mock/projects/{project}/merge_requests/{iid}");
    let answer = client.call("PUT", &path, "", situation).await;
    assert_eq!(answer.status, 204);
}

async fn read(client: &Client, project: u64, iid: u64) -> Value {
    let path = format!("/api/v4/projects/{project}/merge_requests/{iid}");
    client.get(&path, "mock-anna").await.json
}

async fn status(client: &Client, project: u64, iid: u64) -> String {
    let found = read(client, project, iid).await;
    found["detailed_merge_status"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn a_pipeline_can_pass_fail_and_run() {
    let client = Client::new();
    for (pipeline, expected) in [
        ("success", "mergeable"),
        ("failed", "ci_must_pass"),
        ("running", "ci_still_running"),
    ] {
        put(&client, 107, 3, json!({ "pipeline": pipeline })).await;
        let found = read(&client, 107, 3).await;
        assert_eq!(found["detailed_merge_status"], expected);
        assert_eq!(found["head_pipeline"]["status"], pipeline);
        let ended = !found["head_pipeline"]["finished_at"].is_null();
        assert_eq!(ended, pipeline != "running");
    }
}

#[tokio::test]
async fn a_failed_pipeline_only_matters_where_it_has_to_pass() {
    let client = Client::new();
    put(&client, 101, 1, json!({ "pipeline": "failed" })).await;
    let found = read(&client, 101, 1).await;
    assert_eq!(found["head_pipeline"]["status"], "failed");
    assert_eq!(found["detailed_merge_status"], "mergeable");
}

#[tokio::test]
async fn a_push_starts_a_new_pipeline() {
    let client = Client::new();
    let before = read(&client, 107, 1).await;
    let push = "/mock/projects/107/merge_requests/1/push";
    assert_eq!(client.call("POST", push, "", json!({})).await.status, 201);
    let after = read(&client, 107, 1).await;
    assert_eq!(after["detailed_merge_status"], "ci_still_running");
    assert_eq!(after["head_pipeline"]["sha"], after["sha"]);
    assert_ne!(after["head_pipeline"]["id"], before["head_pipeline"]["id"]);

    let push = "/mock/projects/101/merge_requests/1/push";
    assert_eq!(client.call("POST", push, "", json!({})).await.status, 201);
    assert_eq!(read(&client, 101, 1).await["head_pipeline"], Value::Null);
}

#[tokio::test]
async fn conflicts_can_be_made_and_taken_back() {
    let client = Client::new();
    put(&client, 107, 1, json!({ "conflicts": true })).await;
    let found = read(&client, 107, 1).await;
    assert_eq!(found["detailed_merge_status"], "conflict");
    assert_eq!(found["has_conflicts"], true);
    assert_eq!(found["merge_status"], "cannot_be_merged");
    put(&client, 107, 1, json!({ "conflicts": false })).await;
    assert_eq!(status(&client, 107, 1).await, "mergeable");
    put(&client, 107, 5, json!({ "conflicts": false })).await;
    assert_eq!(status(&client, 107, 5).await, "conflict");
}

#[tokio::test]
async fn any_other_reason_can_be_given() {
    let client = Client::new();
    for reason in ["not_approved", "checking", "something_new"] {
        let situation = json!({ "detailed_merge_status": reason });
        put(&client, 107, 1, situation).await;
        assert_eq!(status(&client, 107, 1).await, reason);
        put(&client, 107, 1, json!({ "pipeline": "success" })).await;
        assert_eq!(status(&client, 107, 1).await, reason);
    }
    put(&client, 107, 1, json!({ "detailed_merge_status": null })).await;
    assert_eq!(status(&client, 107, 1).await, "mergeable");
}

#[tokio::test]
async fn situations_that_cant_be_are_refused() {
    let client = Client::new();
    let path = "/mock/projects/107/merge_requests/1";
    for situation in [
        json!({ "pipeline": "exploded" }),
        json!({ "conflicts": "many" }),
        json!({ "detailed_merge_status": "mergeable" }),
        json!({ "detailed_merge_status": "" }),
        json!({ "status": "conflict" }),
        Value::Null,
    ] {
        let answer = client.call("PUT", path, "", situation.clone()).await;
        assert_eq!(answer.status, 400, "{situation}");
        assert!(answer.json["error"].is_string());
    }
    let missing = "/mock/projects/107/merge_requests/99";
    let missing = client.call("PUT", missing, "", json!({})).await;
    assert_eq!(missing.status, 404);
}

#[tokio::test]
async fn the_page_shows_what_keeps_it_from_being_merged() {
    let client = Client::new();
    let path = "/mock/projects/107/merge_requests/1";
    let before = client.get("/mock/state", "").await.json;
    put(&client, 107, 1, json!({ "conflicts": true })).await;
    let after = client.get("/mock/state", "").await.json;
    assert_ne!(before["revision"], after["revision"]);
    let shown = client.get(path, "").await.json;
    assert_eq!(shown["merge_status"], "conflict");
    assert_eq!(shown["pipeline"], "success");
    assert_eq!(shown["made_to_conflict"], true);
}
