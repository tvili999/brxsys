use serde_json::{Value, json};

use super::Client;

const COMMITS: &str = "/api/v4/projects/101/repository/commits";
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

#[tokio::test]
async fn one_commit_has_stats_and_a_diff() {
    let client = Client::new();
    let push = "/mock/projects/101/merge_requests/1/push";
    let files = json!({ "files": { "new.md": "New\nfile\n" } });
    client.call("POST", push, "", files).await;
    let before = commits(&client, &format!("{MERGE_REQUEST}/commits")).await;

    let head = format!("{COMMITS}/feature-1");
    let commit = client.get(&head, "mock-anna").await.json;
    assert_eq!(
        commit["stats"],
        json!({ "additions": 2, "deletions": 0, "total": 2 })
    );
    assert_eq!(commit["parent_ids"], json!([before[1]["id"]]));
    let id = commit["id"].as_str().unwrap();
    for name in [id, &id[..8]] {
        let same = client.get(&format!("{COMMITS}/{name}"), "mock-anna").await;
        assert_eq!(same.json, commit);
    }

    let diff = client
        .get(&format!("{head}/diff?unidiff=true"), "mock-anna")
        .await;
    assert_eq!(diff.header("x-total"), "1");
    let text = "--- /dev/null\n+++ b/new.md\n@@ -0,0 +1,2 @@\n+New\n+file\n";
    assert_eq!(diff.json[0]["diff"], text);
    assert_eq!(diff.json[0]["generated_file"], Value::Null);

    for path in ["nothing", "nothing/diff"] {
        let missing = client.get(&format!("{COMMITS}/{path}"), "mock-anna").await;
        assert_eq!(missing.status, 404);
        assert_eq!(missing.json, json!({ "message": "404 Commit Not Found" }));
        let hidden = client.get(&format!("{COMMITS}/{path}"), "mock-cara").await;
        assert_eq!(hidden.json, json!({ "message": "404 Project Not Found" }));
    }
}

#[tokio::test]
async fn a_merge_commit_is_compared_with_its_first_parent() {
    let client = Client::new();
    let merged = client
        .get("/api/v4/projects/101/merge_requests/4", "mock-anna")
        .await;
    let id = merged.json["merge_commit_sha"].as_str().unwrap();
    let commit = client
        .get(&format!("{COMMITS}/{id}"), "mock-anna")
        .await
        .json;
    assert_eq!(commit["parent_ids"][1], merged.json["sha"]);
    let diff = client
        .get(&format!("{COMMITS}/{id}/diff"), "mock-anna")
        .await
        .json;
    assert_eq!(diff.as_array().unwrap().len(), 1);
    assert_eq!(diff[0]["new_path"], "src/Banner.tsx");
    assert_eq!(diff[0]["deleted_file"], true);
}

#[tokio::test]
async fn a_large_commit_has_its_diff_in_pages() {
    let client = Client::new();
    let diff = client
        .get(&format!("{COMMITS}/feature-3/diff?page=2"), "mock-anna")
        .await;
    assert_eq!(
        (diff.header("x-total"), diff.header("x-prev-page")),
        ("160", "1")
    );
    assert_eq!(diff.json.as_array().unwrap().len(), 20);
}
