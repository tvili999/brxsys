use serde_json::{Value, json};

use super::Client;

const PROJECTS: &str = "/api/v4/projects";
const SHOP: &str = "/api/v4/projects/example%2Fplatform%2Fweb%2Fshop";

async fn rename(client: &Client, project: u64, path: &str) -> u16 {
    let place = format!("/mock/projects/{project}");
    let answer = client.call("PUT", &place, "", json!({ "path": path }));
    answer.await.status.as_u16()
}

#[tokio::test]
async fn many_projects_are_added_for_everyone() {
    let client = Client::new();
    for (count, status) in [(0, 400), (5001, 400), (1000, 201), (2, 201)] {
        let body = json!({ "count": count });
        let answer = client.call("POST", "/mock/projects", "", body).await;
        assert_eq!(answer.status, status, "{count}");
    }
    let path = format!("{PROJECTS}?membership=true&per_page=100");
    let page = client.get(&path, "mock-cara").await;
    assert_eq!(page.header("x-total"), "1003");
    let path = format!("{PROJECTS}?search=project-1002");
    let found = client.get(&path, "mock-cara").await.json;
    assert_eq!(found[0]["path_with_namespace"], "example/many/project-1002");
}

#[tokio::test]
async fn projects_are_found_by_their_groups_when_asked() {
    let client = Client::new();
    for (more, total) in [("", "0"), ("&search_namespaces=true", "24")] {
        let path = format!("{PROJECTS}?search=libraries{more}");
        let found = client.get(&path, "mock-anna").await;
        assert_eq!(found.header("x-total"), total);
    }
}

#[tokio::test]
async fn a_former_address_redirects_to_the_renamed_project() {
    let client = Client::new();
    assert_eq!(rename(&client, 101, "example/store").await, 204);
    let moved = client
        .get(&format!("{SHOP}/merge_requests?state=opened"), "mock-anna")
        .await;
    assert_eq!(moved.status, 303);
    let to = "http://localhost:8929/api/v4/projects/101/merge_requests?state=opened";
    assert_eq!(moved.header("location"), to);
    let project = client.get("/api/v4/projects/101", "mock-anna").await.json;
    assert_eq!(project["path_with_namespace"], "example/store");
    let note = client
        .call("POST", &format!("{SHOP}/x"), "mock-anna", Value::Null)
        .await;
    assert_eq!(note.status, 405);

    assert_eq!(rename(&client, 102, "example/platform/web/shop").await, 204);
    let taken_over = client.get(SHOP, "mock-ben").await;
    assert_eq!(taken_over.json["id"], 102);
}

#[tokio::test]
async fn a_name_that_is_taken_or_wrong_is_refused() {
    let client = Client::new();
    for path in ["example/handbook", "shop", "example//shop", "example/a b"] {
        assert_eq!(rename(&client, 101, path).await, 400, "{path}");
    }
    assert_eq!(rename(&client, 9, "example/store").await, 404);
}
