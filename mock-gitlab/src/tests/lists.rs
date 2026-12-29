use serde_json::{Value, json};

use super::Client;

const PROJECTS: &str = "/api/v4/projects";
const SHOP: &str = "/api/v4/projects/101/merge_requests";

async fn listed(client: &Client, path: &str, token: &str, key: &str) -> Vec<Value> {
    let answer = client.get(path, token).await;
    assert_eq!(answer.status, 200, "{path}");
    let items = answer.json.as_array().unwrap().iter();
    items.map(|item| item[key].clone()).collect()
}

#[tokio::test]
async fn only_visible_projects_are_listed() {
    let client = Client::new();
    let ids = async |query: &str, token| {
        let path = format!("{PROJECTS}?per_page=100&order_by=id&sort=asc&{query}");
        listed(&client, &path, token, "id").await
    };
    assert_eq!(ids("", "").await, [103]);
    assert_eq!(ids("", "mock-cara").await, [103]);
    assert_eq!(
        ids("membership=true", "mock-cara").await,
        Vec::<Value>::new()
    );
    assert_eq!(ids("membership=true", "").await, Vec::<Value>::new());
    assert_eq!(ids("", "mock-anna").await, [101, 103]);
    assert_eq!(ids("", "mock-ben").await, [101, 102, 103]);
    assert!(
        !ids("membership=true", "mock-ben")
            .await
            .contains(&json!(103))
    );

    let scope = client.get(PROJECTS, "mock-anna-user").await;
    assert_eq!(scope.status, 403);
}

#[tokio::test]
async fn projects_are_searched_ordered_and_in_pages() {
    let client = Client::new();
    let first = format!("{PROJECTS}?per_page=1&search=e");
    let page = client.get(&first, "mock-ben").await;
    assert_eq!(page.header("x-total"), "3");
    assert!(
        page.header("link")
            .contains("search=e&page=2&per_page=1>; rel=\"next\"")
    );

    let newest = listed(&client, PROJECTS, "mock-ben", "id").await;
    assert_eq!(newest, [102, 103, 101]);
    let by_name = format!("{PROJECTS}?order_by=name&sort=asc");
    let names = listed(&client, &by_name, "mock-ben", "name").await;
    assert_eq!(names, ["api", "handbook", "shop"]);
    for (search, found) in [
        ("SHO", vec!["shop"]),
        ("web+shop", vec!["shop"]),
        ("platform", vec![]),
    ] {
        let path = format!("{PROJECTS}?search={search}");
        assert_eq!(
            listed(&client, &path, "mock-anna", "name").await,
            found,
            "{search}"
        );
    }
    let wrong = client
        .get(&format!("{PROJECTS}?order_by=x"), "mock-anna")
        .await;
    assert_eq!(wrong.status, 400);
    assert_eq!(
        wrong.json,
        json!({ "error": "order_by does not have a valid value" })
    );
}

#[tokio::test]
async fn simple_projects_have_fewer_fields() {
    let client = Client::new();
    let search = format!("{PROJECTS}?search=shop");
    let whole = client.get(&search, "mock-anna").await.json[0].take();
    let access = &whole["permissions"]["project_access"]["access_level"];
    assert_eq!(
        (access, &whole["default_branch"]),
        (&json!(40), &json!("main"))
    );
    let simple = client
        .get(&format!("{search}&simple=true"), "mock-anna")
        .await
        .json[0]
        .take();
    assert_eq!(simple.get("permissions"), None);
    assert_eq!(simple["path_with_namespace"], "example/platform/web/shop");
    assert_eq!(simple["namespace"]["full_path"], "example/platform/web");
    let anonymous = client.get(PROJECTS, "").await.json[0].take();
    assert_eq!(anonymous.get("permissions"), None);
}

#[tokio::test]
async fn merge_requests_are_filtered_and_ordered() {
    let client = Client::new();
    for (query, found) in [
        ("state=opened&order_by=title&sort=asc", vec![3, 2, 1]),
        ("state=merged", vec![4]),
        ("state=closed", vec![]),
        ("source_branch=feature-3", vec![3]),
        ("search=DELIVERY+basket", vec![1]),
        ("search=weekends", vec![1]),
        ("search=nothing", vec![]),
        ("sort=asc", vec![1, 2, 3, 4]),
        ("", vec![4, 3, 2, 1]),
    ] {
        let path = format!("{SHOP}?{query}");
        assert_eq!(
            listed(&client, &path, "mock-anna", "iid").await,
            found,
            "{query}"
        );
    }
    for wrong in ["state=x", "order_by=x", "sort=x"] {
        let answer = client.get(&format!("{SHOP}?{wrong}"), "mock-anna").await;
        assert_eq!(answer.status, 400);
    }
    assert_eq!(client.get(SHOP, "mock-cara").await.status, 404);
}

#[tokio::test]
async fn merge_requests_in_a_list_lack_what_only_one_has() {
    let client = Client::new();
    let path = format!("{SHOP}?source_branch=feature-1");
    let listed = client.get(&path, "mock-anna").await.json[0].take();
    let one = client.get(&format!("{SHOP}/1"), "mock-anna").await.json;
    assert_eq!(listed["user_notes_count"], one["user_notes_count"]);
    assert_eq!(listed["user_notes_count"], 8);
    assert_eq!(listed["sha"], one["sha"]);
    for field in ["diff_refs", "changes_count", "head_pipeline", "user"] {
        assert!(
            one.get(field).is_some() && listed.get(field).is_none(),
            "{field}"
        );
    }
}

#[tokio::test]
async fn branches_and_tags_are_listed() {
    let client = Client::new();
    let shop = "/api/v4/projects/101/repository";
    let path = format!("{shop}/branches");
    let names = listed(&client, &path, "mock-anna", "name").await;
    let mut sorted = names.clone();
    sorted.sort_by_key(|name| name.as_str().unwrap().to_owned());
    assert_eq!((names.len(), &names), (6, &sorted));
    let branches = client.get(&path, "mock-ben").await.json;
    let named = |name: &str| {
        let mut branches = branches.as_array().unwrap().iter();
        branches.find(|it| it["name"] == name).unwrap()
    };
    let main = named("main");
    assert_eq!(
        (&main["default"], &main["can_push"]),
        (&json!(true), &json!(false))
    );
    assert_eq!(named("feature-4")["merged"], true);
    assert_eq!(named("feature-1")["merged"], false);

    let tags = client.get(&format!("{shop}/tags"), "mock-anna").await;
    assert_eq!(
        (&tags.json[0]["name"], &tags.json[1]["name"]),
        (&json!("v1.0.0"), &json!("v0.1.0"))
    );
    assert_eq!(tags.json[0]["commit"]["id"], tags.json[0]["target"]);
    assert_eq!(tags.header("x-total"), "2");
    for list in [
        "branches",
        "tags",
        "commits",
        "commits/main",
        "commits/main/diff",
    ] {
        let hidden = client.get(&format!("{shop}/{list}"), "mock-cara").await;
        assert_eq!(
            hidden.json,
            json!({ "message": "404 Project Not Found" }),
            "{list}"
        );
    }
}
