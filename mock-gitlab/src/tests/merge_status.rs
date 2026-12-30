use serde_json::{Value, json};

use super::Client;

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
async fn who_may_merge_depends_on_the_project() {
    let client = Client::new();
    for (project, token, can_merge) in [
        ("101", "mock-ben", true),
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
    for (project, developers) in [(INVOICES, false), ("/api/v4/projects/101", true)] {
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
