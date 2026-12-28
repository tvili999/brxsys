use serde_json::{Value, json};

use super::Client;

const SHOP: &str = "/api/v4/projects/101/merge_requests/1";
const PUSH: &str = "/mock/projects/101/merge_requests/1/push";
const SUMMARY: &str = "src/basket/summary.ts";

/// Comments on a line of `summary.ts`, and gives the discussion's path.
async fn comment(client: &Client, lines: Value) -> String {
    let mut position = client.get(SHOP, "mock-anna").await.json["diff_refs"].take();
    position["position_type"] = "text".into();
    position["old_path"] = SUMMARY.into();
    position["new_path"] = SUMMARY.into();
    for (key, value) in lines.as_object().unwrap() {
        position[key] = value.clone();
    }
    let body = json!({ "body": "Here", "position": position });
    let path = format!("{SHOP}/discussions");
    let answer = client.call("POST", &path, "mock-ben", body).await;
    assert_eq!(answer.status, 201);
    format!("{path}/{}", answer.json["id"].as_str().unwrap())
}

async fn head(client: &Client) -> Value {
    client.get(SHOP, "mock-anna").await.json["sha"].take()
}

#[tokio::test]
async fn comments_move_with_their_lines_or_become_outdated() {
    let client = Client::new();
    let changed = comment(&client, json!({ "new_line": 9 })).await;
    let unchanged = comment(&client, json!({ "old_line": 16, "new_line": 16 })).await;
    let removed = comment(&client, json!({ "old_line": 9 })).await;
    let restored = comment(&client, json!({ "old_line": 2 })).await;
    let range = json!({
        "start": { "old_line": 12, "new_line": 12 },
        "end": { "old_line": 14, "new_line": 14 },
    });
    let range = json!({ "old_line": 14, "new_line": 14, "line_range": range });
    let range = comment(&client, range).await;
    let before = head(&client).await;

    let push = json!({ "change_lines": [
        { "path": SUMMARY, "new_line": 9 },
        { "path": SUMMARY, "old_line": 2 },
    ] });
    let pushed = client.call("POST", PUSH, "", push).await;
    assert_eq!(pushed.status, 201);
    let now = head(&client).await;
    assert_ne!(now, before);
    let versions = client.get(&format!("{SHOP}/versions"), "mock-anna").await;
    assert_eq!(versions.json[0]["id"], pushed.json["version_id"]);
    assert_eq!(versions.json[0]["head_commit_sha"], now);

    for path in [changed, restored] {
        let discussion = client.get(&path, "mock-anna").await.json;
        assert_eq!(discussion["notes"][0]["position"]["head_sha"], before);
        let last = &discussion["notes"][1];
        assert_eq!(
            (&last["system"], &last["resolvable"]),
            (&json!(true), &json!(false))
        );
        assert!(
            last["body"]
                .as_str()
                .unwrap()
                .starts_with("changed this line in")
        );
    }
    // The restored line pushed them down by one.
    for (path, old, new) in [
        (unchanged, json!(16), json!(17)),
        (removed, json!(9), Value::Null),
        (range.clone(), json!(14), json!(15)),
    ] {
        let position = client.get(&path, "mock-anna").await.json["notes"][0]["position"].take();
        assert_eq!(position["head_sha"], now);
        assert_eq!((&position["old_line"], &position["new_line"]), (&old, &new));
    }
    let range = client.get(&range, "mock-anna").await.json;
    let range = &range["notes"][0]["position"]["line_range"];
    assert_eq!(range["start"]["new_line"], 13);
    assert_eq!(range["end"]["new_line"], 15);
}

#[tokio::test]
async fn files_can_be_added_changed_and_deleted() {
    let client = Client::new();
    let files = json!({ "files": {
        "new.md": "New\n",
        "pnpm-lock.yaml": "changed\n",
        "src/basket/delivery.ts": null,
    } });
    client.call("POST", PUSH, "", files).await;
    let files = client.get(&format!("{SHOP}/diffs"), "mock-anna").await.json;
    let paths: Vec<&str> = files
        .as_array()
        .unwrap()
        .iter()
        .map(|file| file["new_path"].as_str().unwrap())
        .collect();
    assert!(paths.contains(&"new.md"));
    // The merge request had added it, so nothing is left of it.
    assert!(!paths.contains(&"src/basket/delivery.ts"));
    let lock = &files[paths
        .iter()
        .position(|path| *path == "pnpm-lock.yaml")
        .unwrap()];
    assert!(lock["diff"].as_str().unwrap().contains("+changed\n"));
}

#[tokio::test]
async fn a_push_needs_nothing_said() {
    let client = Client::new();
    // Also to an empty merge request.
    for iid in [1, 2, 4] {
        let push = format!("/mock/projects/101/merge_requests/{iid}/push");
        assert_eq!(client.call("POST", &push, "", json!({})).await.status, 201);
        let diffs = format!("/api/v4/projects/101/merge_requests/{iid}/diffs");
        let diffs = client.get(&diffs, "mock-anna").await.json.to_string();
        assert!(diffs.contains("Pushed as version"), "{iid}");
    }
}

#[tokio::test]
async fn a_push_that_cant_be_is_refused() {
    let client = Client::new();
    let before = head(&client).await;
    for push in [
        json!({ "change_lines": [{ "path": "none.md", "new_line": 1 }] }),
        json!({ "change_lines": [{ "path": SUMMARY, "new_line": 999 }] }),
        json!({ "change_lines": [{ "path": SUMMARY }] }),
        json!({ "file": {} }),
        Value::Null,
    ] {
        let answer = client.call("POST", PUSH, "", push).await;
        assert_eq!(answer.status, 400);
        assert!(answer.json["error"].is_string());
    }
    let missing = client.call(
        "POST",
        "/mock/projects/9/merge_requests/1/push",
        "",
        json!({}),
    );
    assert_eq!(missing.await.status, 404);
    assert_eq!(head(&client).await, before);
}

#[tokio::test]
async fn a_reset_brings_back_the_sample_data() {
    let client = Client::new();
    let before = head(&client).await;
    client.call("POST", PUSH, "", json!({})).await;
    comment(&client, json!({ "new_line": 9 })).await;
    let reset = client.call("POST", "/mock/reset", "", Value::Null).await;
    assert_eq!(reset.status, 204);
    assert_eq!(head(&client).await, before);
    let discussions = client
        .get(&format!("{SHOP}/discussions"), "mock-anna")
        .await;
    assert_eq!(discussions.header("x-total"), "7");
}
