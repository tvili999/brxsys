use std::time::Duration;

use serde_json::{Value, json};
use tokio::time::timeout;

use super::{Answer, Client, history::check_that_every_commit_changes_what_its_first_parent_has};

const SHOP: &str = "/api/v4/projects/101";
const HANDBOOK: &str = "/api/v4/projects/103";
const MONOREPO: &str = "/api/v4/projects/104";
const PAYMENTS: &str = "/api/v4/projects/107";
const INVOICES: &str = "/api/v4/projects/108";

async fn read(client: &Client, path: &str) -> Value {
    let answer = client.get(path, "mock-anna").await;
    assert_eq!(answer.status, 200, "{path}");
    answer.json
}

async fn merge(client: &Client, project: &str, iid: u64, token: &str, body: Value) -> Answer {
    let path = format!("{project}/merge_requests/{iid}/merge");
    client.call("PUT", &path, token, body).await
}

async fn merge_request(client: &Client, project: &str, iid: u64) -> Value {
    read(client, &format!("{project}/merge_requests/{iid}")).await
}

async fn main_log(client: &Client, project: &str) -> Vec<Value> {
    let path = format!("{project}/repository/commits?order=topo");
    read(client, &path).await.as_array().unwrap().clone()
}

async fn branches(client: &Client, project: &str) -> Vec<String> {
    let path = format!("{project}/repository/branches?per_page=100");
    let branches = read(client, &path).await;
    let branches = branches.as_array().unwrap().iter();
    branches
        .map(|it| it["name"].as_str().unwrap().to_owned())
        .collect()
}

fn titles(commits: &[Value]) -> Vec<&str> {
    let commits = commits.iter();
    commits.map(|it| it["title"].as_str().unwrap()).collect()
}

#[tokio::test]
async fn merge_makes_a_merge_commit_also_when_behind() {
    let client = Client::new();
    let before = main_log(&client, SHOP).await;
    let open = merge_request(&client, SHOP, 1).await;
    let merged = merge(&client, SHOP, 1, "mock-ben", json!({ "sha": open["sha"] })).await;
    assert_eq!(merged.status, 200);
    assert_eq!(merged.json["state"], "merged");
    assert_eq!(merged.json["merge_user"]["username"], "ben");
    assert_eq!(merged.json["merged_by"], merged.json["merge_user"]);
    assert!(merged.json["merged_at"].is_string());
    assert_eq!(merged.json["squash_commit_sha"], Value::Null);

    let after = main_log(&client, SHOP).await;
    assert_eq!(after[0]["id"], merged.json["merge_commit_sha"]);
    assert_eq!(
        after[0]["parent_ids"],
        json!([before[0]["id"], open["sha"]])
    );
    assert_eq!(after[0]["author_name"], "Ben Example");
    assert_eq!(after[0]["title"], "Merge branch 'feature-1' into 'main'");
    assert!(!branches(&client, SHOP).await.contains(&"feature-1".into()));

    let commits = format!("{SHOP}/merge_requests/1/commits");
    assert_eq!(read(&client, &commits).await.as_array().unwrap().len(), 4);
    let again = merge_request(&client, SHOP, 1).await;
    assert_eq!(again["merged_at"], merged.json["merged_at"]);
    check_that_every_commit_changes_what_its_first_parent_has(&client);
}

#[tokio::test]
async fn merging_with_a_squash_makes_one_commit_of_several() {
    let client = Client::new();
    let body = json!({ "squash": true, "should_remove_source_branch": false });
    let merged = merge(&client, SHOP, 1, "mock-anna", body).await.json;
    let log = main_log(&client, SHOP).await;
    let squashed = &merged["squash_commit_sha"];
    assert_eq!(log[0]["parent_ids"][1], *squashed);
    let commit = log.iter().find(|it| it["id"] == *squashed).unwrap();
    assert_eq!(commit["title"], "Show the delivery date in the basket");
    let diff = format!(
        "{SHOP}/repository/commits/{}/diff",
        squashed.as_str().unwrap()
    );
    let diff = read(&client, &diff).await;
    assert_eq!(
        diff.as_array().unwrap().len().to_string(),
        merged["changes_count"].as_str().unwrap()
    );
    assert!(!titles(&log).contains(&"Write down when orders arrive"));
    assert_eq!(merged["squash"], true);
    assert_eq!(merged["should_remove_source_branch"], false);
    assert!(branches(&client, SHOP).await.contains(&"feature-1".into()));
    check_that_every_commit_changes_what_its_first_parent_has(&client);
}

#[tokio::test]
async fn rebase_merge_makes_a_merge_commit_and_the_others_need_a_rebase() {
    let client = Client::new();
    let before = main_log(&client, PAYMENTS).await;
    let merged = merge(&client, PAYMENTS, 1, "mock-anna", json!({})).await;
    assert_eq!(merged.status, 200);
    let after = main_log(&client, PAYMENTS).await;
    assert_eq!(
        titles(&after[..4]),
        [
            "Merge branch 'change-1' into 'main'",
            "Write down what changes",
            "Pay by card",
            titles(&before)[0],
        ]
    );
    assert_eq!(after[0]["id"], merged.json["merge_commit_sha"]);
    assert_eq!(after[2]["parent_ids"], json!([before[0]["id"]]));
    for iid in [2, 3, 4] {
        let other = merge_request(&client, PAYMENTS, iid).await;
        assert_eq!(other["detailed_merge_status"], "need_rebase", "!{iid}");
    }
    let refused = merge(&client, PAYMENTS, 3, "mock-anna", json!({})).await;
    assert_eq!(refused.status, 405);
}

#[tokio::test]
async fn ff_moves_the_target_without_a_merge_commit() {
    let client = Client::new();
    let before = main_log(&client, INVOICES).await;
    let body = json!({ "squash": false });
    let merged = merge(&client, INVOICES, 1, "mock-ben", body).await.json;
    assert_eq!(merged["merge_commit_sha"], Value::Null);
    let after = main_log(&client, INVOICES).await;
    assert_eq!(after[0]["id"], merged["sha"]);
    assert_eq!(after.len(), before.len() + 2);
    assert!(
        branches(&client, INVOICES)
            .await
            .contains(&"change-1".into())
    );
    let other = merge_request(&client, INVOICES, 2).await;
    assert_eq!(other["detailed_merge_status"], "need_rebase");
}

#[tokio::test]
async fn ff_with_a_squash_adds_one_commit() {
    let client = Client::new();
    let before = main_log(&client, INVOICES).await;
    let merged = merge(&client, INVOICES, 1, "mock-ben", json!({}))
        .await
        .json;
    let after = main_log(&client, INVOICES).await;
    assert_eq!(after[0]["id"], merged["squash_commit_sha"]);
    assert_eq!(after[0]["parent_ids"], json!([before[0]["id"]]));
    assert_eq!(after[0]["author_name"], "Anna Example");
    assert_eq!(after[0]["committer_name"], "Ben Example");
    check_that_every_commit_changes_what_its_first_parent_has(&client);
}

#[tokio::test]
async fn a_project_can_decide_about_squashing() {
    let client = Client::new();
    let body = json!({ "squash": false });
    let always = merge(&client, HANDBOOK, 1, "mock-anna", body).await.json;
    assert!(always["squash_commit_sha"].is_string());
    let body = json!({ "squash": true });
    let never = merge(&client, MONOREPO, 345, "mock-anna", body).await.json;
    assert_eq!(
        (&never["state"], &never["squash_commit_sha"]),
        (&json!("merged"), &Value::Null)
    );
}

#[tokio::test]
async fn an_old_sha_merges_nothing() {
    let client = Client::new();
    let old = merge_request(&client, SHOP, 1).await["sha"].take();
    let push = "/mock/projects/101/merge_requests/1/push";
    assert_eq!(client.call("POST", push, "", json!({})).await.status, 201);
    let before = main_log(&client, SHOP).await;
    let new = merge_request(&client, SHOP, 1).await["sha"].take();
    for sha in [&old, &json!("")] {
        let refused = merge(&client, SHOP, 1, "mock-anna", json!({ "sha": sha })).await;
        assert_eq!(refused.status, 409);
        let new = new.as_str().unwrap();
        let message = format!("SHA does not match HEAD of source branch: {new}");
        assert_eq!(refused.json, json!({ "message": message }));
    }
    assert_eq!(merge_request(&client, SHOP, 1).await["state"], "opened");
    assert_eq!(main_log(&client, SHOP).await, before);
    let merged = merge(&client, SHOP, 1, "mock-anna", json!({ "sha": new })).await;
    assert_eq!(merged.status, 200);
}

#[tokio::test]
async fn what_isnt_mergeable_is_refused_and_stays_as_it_was() {
    let client = Client::new();
    for iid in 2..=7 {
        let before = merge_request(&client, PAYMENTS, iid).await;
        let body = json!({ "squash": true });
        let refused = merge(&client, PAYMENTS, iid, "mock-anna", body).await;
        assert_eq!(refused.status, 405, "!{iid}");
        assert_eq!(refused.json, json!({ "message": "405 Method Not Allowed" }));
        assert_eq!(merge_request(&client, PAYMENTS, iid).await, before);
    }
    for iid in [2, 4, 6] {
        let refused = merge(&client, SHOP, iid, "mock-anna", json!({})).await;
        assert_eq!(refused.status, 405, "shop !{iid}");
    }
}

#[tokio::test]
async fn only_who_may_merge_can() {
    let client = Client::new();
    for (project, token, status) in [
        (PAYMENTS, "mock-ben", 401),
        (INVOICES, "mock-anna", 401),
        (HANDBOOK, "mock-cara", 401),
        (HANDBOOK, "", 401),
        (PAYMENTS, "mock-cara", 404),
        (PAYMENTS, "mock-anna-read", 403),
        (PAYMENTS, "mock-anna", 200),
        (INVOICES, "mock-ben", 200),
    ] {
        let answer = merge(&client, project, 1, token, json!({})).await;
        assert_eq!(answer.status, status, "{token} {project}");
    }
}

#[tokio::test]
async fn a_merge_that_is_answered_late_is_carried_out() {
    let client = Client::new();
    let failure = json!({ "kind": "delay", "seconds": 60, "method": "PUT", "path": "/1/merge" });
    let failure = client.call("POST", "/mock/failures", "", failure).await;
    assert_eq!(failure.status, 201);
    let given_up = merge(&client, PAYMENTS, 1, "mock-anna", json!({}));
    assert!(timeout(Duration::from_millis(100), given_up).await.is_err());
    let found = merge_request(&client, PAYMENTS, 1).await;
    assert_eq!(found["state"], "merged");
}

#[tokio::test]
async fn a_merge_that_fails_or_is_never_answered_isnt_carried_out() {
    let client = Client::new();
    for failure in [
        json!({ "kind": "error", "status": 502, "path": "/1/merge", "times": 1 }),
        json!({ "kind": "no_answer", "path": "/1/merge", "times": 1 }),
        json!({ "kind": "rate_limit", "path": "/1/merge", "times": 1 }),
    ] {
        let on = client
            .call("POST", "/mock/failures", "", failure.clone())
            .await;
        assert_eq!(on.status, 201);
        let answer = merge(&client, PAYMENTS, 1, "mock-anna", json!({}));
        let answer = timeout(Duration::from_millis(100), answer).await;
        assert!(
            answer.is_err() || answer.unwrap().status != 200,
            "{failure}"
        );
        client
            .call("DELETE", "/mock/failures", "", Value::Null)
            .await;
        let found = merge_request(&client, PAYMENTS, 1).await;
        assert_eq!(found["state"], "opened", "{failure}");
    }
}

#[tokio::test]
async fn nothing_can_be_pushed_to_a_deleted_branch() {
    let client = Client::new();
    merge(&client, PAYMENTS, 1, "mock-anna", json!({})).await;
    let push = "/mock/projects/107/merge_requests/1/push";
    assert_eq!(client.call("POST", push, "", json!({})).await.status, 400);
}
