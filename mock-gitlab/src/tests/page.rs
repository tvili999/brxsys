use serde_json::{Value, json};

use super::Client;

const MERGE_REQUEST: &str = "/mock/projects/101/merge_requests/1";

#[tokio::test]
async fn it_is_served_also_under_a_path() {
    for (url, paths) in [
        (
            "http://localhost:8929",
            &["/", "/page.js", "/merging.js", "/page.css"][..],
        ),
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
async fn the_addresses_of_the_api_lead_to_it() {
    let client = Client::at("http://localhost:8929/gitlab");
    for (path, page) in [
        (
            "/gitlab/example/platform/web/shop/-/merge_requests/1/diffs",
            "/gitlab/#/mr/example%2Fplatform%2Fweb%2Fshop/1",
        ),
        (
            "/gitlab/-/user_settings/personal_access_tokens?name=x",
            "/gitlab/#/users",
        ),
        (
            "/gitlab/example/platform/payments/-/pipelines/7002401",
            "/gitlab/#/mr/example%2Fplatform%2Fpayments/4",
        ),
        ("/gitlab/example/handbook", "/gitlab/#/"),
        (
            "/gitlab/example/platform/web/shop/-/tree/feature-1",
            "/gitlab/#/",
        ),
    ] {
        let answer = client.get(path, "").await;
        assert_eq!(
            (answer.status.as_u16(), answer.header("location")),
            (303, page)
        );
    }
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

#[tokio::test]
async fn a_merge_request_shows_the_commented_lines_of_each_version() {
    let client = Client::new();
    let newest = client.get(MERGE_REQUEST, "").await.json;
    let has_line = |shown: &Value, path: &str, line: Value| {
        let files = shown["changes"].as_array().unwrap();
        let file = files.iter().find(|file| file["new_path"] == path).unwrap();
        let hunks = file["hunks"].as_array().unwrap().iter();
        hunks
            .flat_map(|hunk| hunk["lines"].as_array().unwrap())
            .any(|shown| (&shown[0], &shown[1]) == (&line[0], &line[1]))
    };
    // One is on an unchanged line, which the diff doesn't have.
    let summary = "src/basket/summary.ts";
    assert!(has_line(&newest, summary, json!([22, 22])));
    let first = client
        .get(&format!("{MERGE_REQUEST}?version=101"), "")
        .await
        .json;
    assert!(!has_line(&first, summary, json!([22, 22])));

    let versions: Vec<&Value> = newest["discussions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|discussion| &discussion["version_id"])
        .filter(|version| !version.is_null())
        .collect();
    assert_eq!(versions, [101, 102, 102, 102]);
    let missing = client.get(&format!("{MERGE_REQUEST}?version=9"), "").await;
    assert_eq!(missing.status, 404);
}
