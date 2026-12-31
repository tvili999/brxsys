use std::time::Duration;

use serde_json::{Value, json};

use super::{Answer, Client, history::check_that_every_commit_changes_what_its_first_parent_has};

const SHOP: &str = "/api/v4/projects/101";
const PAYMENTS: &str = "/api/v4/projects/107";
const INVOICES: &str = "/api/v4/projects/108";

async fn read(client: &Client, path: &str) -> Value {
    let answer = client.get(path, "mock-ben").await;
    assert_eq!(answer.status, 200, "{path}");
    answer.json
}

async fn merge_request(client: &Client, project: &str, iid: u64) -> Value {
    let query = "include_rebase_in_progress=true&include_diverged_commits_count=true";
    read(client, &format!("{project}/merge_requests/{iid}?{query}")).await
}

async fn rebase(client: &Client, project: &str, iid: u64, token: &str) -> Answer {
    let path = format!("{project}/merge_requests/{iid}/rebase");
    client.call("PUT", &path, token, Value::Null).await
}

async fn rebased(client: &Client, project: &str, iid: u64) -> Value {
    let answer = rebase(client, project, iid, "mock-ben").await;
    assert_eq!(answer.status, 202);
    assert_eq!(answer.json, json!({ "rebase_in_progress": true }));
    for _ in 0..50 {
        let found = merge_request(client, project, iid).await;
        if found["rebase_in_progress"] == false {
            return found;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the rebase is never done");
}

async fn situation(client: &Client, project: u64, iid: u64, body: Value) {
    let path = format!("/mock/projects/{project}/merge_requests/{iid}");
    assert_eq!(client.call("PUT", &path, "", body).await.status, 204);
}

#[tokio::test]
async fn a_rebase_makes_a_new_version_on_the_newest_target() {
    let client = Client::new();
    let before = merge_request(&client, PAYMENTS, 2).await;
    assert_eq!(before["rebase_in_progress"], false);
    let answer = rebase(&client, PAYMENTS, 2, "mock-ben").await;
    assert_eq!(answer.status, 202);
    let meanwhile = merge_request(&client, PAYMENTS, 2).await;
    assert_eq!(meanwhile["rebase_in_progress"], true);
    assert_eq!(meanwhile["sha"], before["sha"]);
    let twice = rebase(&client, PAYMENTS, 2, "mock-ben").await;
    assert_eq!(twice.status, 409);
    tokio::time::sleep(Duration::from_millis(1500)).await;

    let after = merge_request(&client, PAYMENTS, 2).await;
    assert_eq!(after["rebase_in_progress"], false);
    assert_eq!(after["merge_error"], Value::Null);
    assert_eq!(after["diverged_commits_count"], 0);
    assert_ne!(after["sha"], before["sha"]);
    assert_eq!(after["detailed_merge_status"], "ci_still_running");
    assert_ne!(after["head_pipeline"]["id"], before["head_pipeline"]["id"]);
    let main = read(&client, &format!("{PAYMENTS}/repository/commits/main")).await;
    assert_eq!(after["diff_refs"]["base_sha"], main["id"]);

    let versions = format!("{PAYMENTS}/merge_requests/2/versions");
    let versions = read(&client, &versions).await;
    assert_eq!(versions.as_array().unwrap().len(), 2);
    assert_eq!(versions[0]["head_commit_sha"], after["sha"]);
    let log = format!("{PAYMENTS}/repository/commits?ref_name=change-2&order=topo");
    let log = read(&client, &log).await;
    assert_eq!(log[0]["id"], after["sha"]);
    assert_eq!(log[0]["title"], "Write down what changes");
    assert_eq!(log[1]["title"], "Pay by bank transfer");
    assert_eq!(log[1]["parent_ids"], json!([main["id"]]));
    check_that_every_commit_changes_what_its_first_parent_has(&client);

    situation(&client, 107, 2, json!({ "pipeline": "success" })).await;
    let merge = format!("{PAYMENTS}/merge_requests/2/merge");
    let old = json!({ "sha": before["sha"] });
    assert_eq!(
        client.call("PUT", &merge, "mock-anna", old).await.status,
        409
    );
    let new = json!({ "sha": after["sha"] });
    assert_eq!(
        client.call("PUT", &merge, "mock-anna", new).await.status,
        200
    );
}

#[tokio::test]
async fn a_rebase_keeps_the_authors_and_the_comments() {
    let client = Client::new();
    let commits = format!("{SHOP}/merge_requests/1/commits");
    let before = read(&client, &commits).await;
    let shop = rebased(&client, SHOP, 1).await;
    assert_eq!(shop["head_pipeline"], Value::Null);
    let after = read(&client, &commits).await;
    for (before, after) in before
        .as_array()
        .unwrap()
        .iter()
        .zip(after.as_array().unwrap())
    {
        for field in ["message", "author_name", "authored_date"] {
            assert_eq!(before[field], after[field]);
        }
        assert_ne!(before["id"], after["id"]);
        assert_eq!(after["committer_name"], "Ben Example");
    }
    let discussions = format!("{SHOP}/merge_requests/1/discussions?per_page=100");
    let discussions = read(&client, &discussions).await;
    let discussions = discussions.as_array().unwrap();
    let on_the_newest = discussions
        .iter()
        .filter(|it| it["notes"][0]["position"]["head_sha"] == shop["sha"]);
    assert_eq!(on_the_newest.count(), 3);
    let last = discussions.last().unwrap()["notes"][0]["body"].as_str();
    assert!(last.unwrap().starts_with("added 7 commits\n"));
}

#[tokio::test]
async fn a_rebase_with_conflicts_ends_with_an_error() {
    let client = Client::new();
    situation(&client, 107, 1, json!({ "conflicts": true })).await;
    for iid in [5, 1] {
        let before = merge_request(&client, PAYMENTS, iid).await;
        let after = rebased(&client, PAYMENTS, iid).await;
        let error = after["merge_error"].as_str().unwrap();
        assert!(error.starts_with("Rebase failed: "), "{error}");
        assert_eq!(after["sha"], before["sha"]);
    }
    situation(&client, 107, 1, json!({ "conflicts": false })).await;
    let again = rebased(&client, PAYMENTS, 1).await;
    assert_eq!(again["merge_error"], Value::Null);
}

#[tokio::test]
async fn one_that_isnt_behind_stays_as_it_is() {
    let client = Client::new();
    let before = merge_request(&client, PAYMENTS, 1).await;
    assert_eq!(rebased(&client, PAYMENTS, 1).await, before);
}

#[tokio::test]
async fn a_fast_forward_works_again_after_a_rebase() {
    let client = Client::new();
    for iid in [1, 2] {
        if iid == 2 {
            let found = rebased(&client, INVOICES, iid).await;
            assert_eq!(found["detailed_merge_status"], "mergeable");
        }
        let path = format!("{INVOICES}/merge_requests/{iid}/merge");
        let merged = client.call("PUT", &path, "mock-ben", json!({})).await;
        assert_eq!(merged.status, 200, "!{iid}");
    }
    let log = read(
        &client,
        &format!("{INVOICES}/repository/commits?order=topo"),
    )
    .await;
    assert_eq!(log[0]["title"], "Send the invoices");
    assert_eq!(log[1]["title"], "Number the invoices");
    assert_eq!(log[0]["parent_ids"], json!([log[1]["id"]]));
    check_that_every_commit_changes_what_its_first_parent_has(&client);
}

#[tokio::test]
async fn only_who_can_push_can_rebase_and_only_what_is_open() {
    let client = Client::new();
    for (path, iid, token, status) in [
        ("/api/v4/projects/103", 1, "mock-cara", 403),
        ("/api/v4/projects/103", 1, "", 401),
        (PAYMENTS, 1, "mock-cara", 404),
        (PAYMENTS, 1, "mock-anna-read", 403),
        (SHOP, 4, "mock-anna", 409),
        (SHOP, 6, "mock-anna", 409),
    ] {
        let answer = rebase(&client, path, iid, token).await;
        assert_eq!(answer.status, status, "{path} !{iid} {token}");
    }
    let merge = format!("{PAYMENTS}/merge_requests/1/merge");
    client.call("PUT", &merge, "mock-anna", json!({})).await;
    let deleted = rebase(&client, PAYMENTS, 1, "mock-anna").await;
    assert_eq!(
        (deleted.status.as_u16(), deleted.json),
        (
            403,
            json!({ "message": "403 Forbidden - Source branch does not exist" })
        )
    );
}

#[tokio::test]
async fn a_reset_stops_a_rebase() {
    let client = Client::new();
    rebase(&client, PAYMENTS, 2, "mock-ben").await;
    let reset = client.call("POST", "/mock/reset", "", Value::Null).await;
    assert_eq!(reset.status, 204);
    let before = merge_request(&client, PAYMENTS, 2).await;
    assert_eq!(before["rebase_in_progress"], false);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let after = merge_request(&client, PAYMENTS, 2).await;
    assert_eq!(after["sha"], before["sha"]);
}
