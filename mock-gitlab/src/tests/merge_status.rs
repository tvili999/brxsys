use serde_json::{Value, json};

use super::Client;

const PAYMENTS: &str = "/api/v4/projects/107";
const INVOICES: &str = "/api/v4/projects/108";

async fn read(client: &Client, path: &str, token: &str) -> Value {
    let answer = client.get(path, token).await;
    assert_eq!(answer.status, 200, "{path}");
    answer.json
}

async fn merge_request(client: &Client, project: &str, iid: u64) -> Value {
    let path = format!("{project}/merge_requests/{iid}");
    read(client, &path, "mock-anna").await
}

#[tokio::test]
async fn there_is_a_merge_request_for_each_reason_not_to_merge() {
    let client = Client::new();
    for (iid, status, pipeline, has_conflicts) in [
        (1, "mergeable", "success", false),
        (2, "need_rebase", "success", false),
        (3, "ci_still_running", "running", false),
        (4, "ci_must_pass", "failed", false),
        (5, "conflict", "success", true),
        (6, "draft_status", "success", false),
        (7, "discussions_not_resolved", "success", false),
    ] {
        let found = merge_request(&client, PAYMENTS, iid).await;
        assert_eq!(found["detailed_merge_status"], status, "!{iid}");
        assert_eq!(found["head_pipeline"]["status"], pipeline, "!{iid}");
        assert_eq!(found["head_pipeline"]["sha"], found["sha"], "!{iid}");
        assert_eq!(found["has_conflicts"], has_conflicts, "!{iid}");
        let merge_status = if has_conflicts {
            "cannot_be_merged"
        } else {
            "can_be_merged"
        };
        assert_eq!(found["merge_status"], merge_status, "!{iid}");
    }
    let shop = "/api/v4/projects/101";
    for (iid, status) in [
        (1, "mergeable"),
        (2, "commits_status"),
        (4, "not_open"),
        (6, "not_open"),
    ] {
        let found = merge_request(&client, shop, iid).await;
        assert_eq!(found["detailed_merge_status"], status, "shop !{iid}");
        assert_eq!(found["head_pipeline"], Value::Null);
    }
}

#[tokio::test]
async fn the_status_in_a_list_is_the_same() {
    let client = Client::new();
    let list = format!("{PAYMENTS}/merge_requests?order_by=title&sort=asc");
    let list = read(&client, &list, "mock-anna").await;
    let list = list.as_array().unwrap();
    assert_eq!(list.len(), 7);
    for listed in list {
        let iid = listed["iid"].as_u64().unwrap();
        let one = merge_request(&client, PAYMENTS, iid).await;
        for field in ["detailed_merge_status", "has_conflicts", "squash"] {
            assert_eq!(listed[field], one[field], "{field} of !{iid}");
        }
    }
}

#[tokio::test]
async fn resolving_the_discussions_makes_it_mergeable() {
    let client = Client::new();
    let path = format!("{PAYMENTS}/merge_requests/7");
    let discussions = read(&client, &format!("{path}/discussions"), "mock-anna").await;
    let id = discussions[0]["id"].as_str().unwrap();
    let resolved = client
        .call(
            "PUT",
            &format!("{path}/discussions/{id}"),
            "mock-anna",
            json!({ "resolved": true }),
        )
        .await;
    assert_eq!(resolved.status, 200);
    let now = merge_request(&client, PAYMENTS, 7).await;
    assert_eq!(now["detailed_merge_status"], "mergeable");
}

#[tokio::test]
async fn the_commits_behind_are_counted_when_asked() {
    let client = Client::new();
    for (iid, behind) in [(1, 0), (2, 2)] {
        let path = format!("{PAYMENTS}/merge_requests/{iid}?include_diverged_commits_count=true");
        let found = read(&client, &path, "mock-anna").await;
        assert_eq!(found["diverged_commits_count"], behind, "!{iid}");
    }
    let without = merge_request(&client, PAYMENTS, 2).await;
    assert_eq!(without.get("diverged_commits_count"), None);
}

#[tokio::test]
async fn who_may_merge_depends_on_the_project() {
    let client = Client::new();
    for (project, token, can_merge) in [
        ("101", "mock-ben", true),
        ("107", "mock-anna", true),
        ("107", "mock-ben", false),
        ("108", "mock-anna", false),
        ("108", "mock-ben", true),
        ("103", "mock-anna", true),
        ("103", "mock-cara", false),
        ("103", "", false),
    ] {
        let project = format!("/api/v4/projects/{project}");
        let found = read(&client, &format!("{project}/merge_requests/1"), token).await;
        assert_eq!(found["user"]["can_merge"], can_merge, "{token} {project}");
    }
    for (project, developers) in [(PAYMENTS, false), ("/api/v4/projects/101", true)] {
        let main = format!("{project}/repository/branches?per_page=100");
        let branches = read(&client, &main, "mock-anna").await;
        let mut branches = branches.as_array().unwrap().iter();
        let main = branches.find(|it| it["name"] == "main").unwrap();
        assert_eq!(main["developers_can_merge"], developers, "{project}");
    }
}

#[tokio::test]
async fn a_project_says_how_it_merges() {
    let client = Client::new();
    let settings = async |project: &str| {
        let project = read(&client, project, "mock-anna").await;
        [
            "merge_method",
            "squash_option",
            "remove_source_branch_after_merge",
            "only_allow_merge_if_pipeline_succeeds",
            "only_allow_merge_if_all_discussions_are_resolved",
        ]
        .map(|field| project[field].clone())
    };
    assert_eq!(
        settings("/api/v4/projects/101").await,
        [
            json!("merge"),
            json!("default_off"),
            json!(true),
            json!(false),
            json!(false)
        ]
    );
    assert_eq!(
        settings(PAYMENTS).await,
        [
            json!("rebase_merge"),
            json!("default_off"),
            json!(true),
            json!(true),
            json!(true)
        ]
    );
    assert_eq!(
        settings(INVOICES).await,
        [
            json!("ff"),
            json!("default_on"),
            json!(false),
            json!(false),
            json!(false)
        ]
    );
}

#[tokio::test]
async fn what_is_chosen_for_the_merge_starts_as_the_project_has_it() {
    let client = Client::new();
    for (project, squash, remove) in [
        ("101", false, true),
        ("103", true, true),
        ("104", false, true),
        ("108", true, false),
    ] {
        let path = format!("/api/v4/projects/{project}");
        let found = merge_request(&client, &path, 1).await;
        assert_eq!(found["squash"], squash, "{project}");
        assert_eq!(found["squash_on_merge"], squash, "{project}");
        assert_eq!(found["force_remove_source_branch"], remove, "{project}");
        assert_eq!(found["should_remove_source_branch"], Value::Null);
    }
}
