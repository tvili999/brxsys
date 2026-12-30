use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use super::{ANNA, BEN, World, fail, mock, serve};

async fn test(world: &World, address: &str) -> (StatusCode, String) {
    let body = json!({ "address": address });
    let (status, answer) = world
        .call(ANNA, Method::POST, "/api/servers/test", body)
        .await;
    (
        status,
        answer["error"].as_str().unwrap_or_default().to_owned(),
    )
}

#[tokio::test]
async fn everyone_can_change_the_servers() {
    let world = World::new().await;
    assert_eq!(
        world.get(ANNA, "/review/v1/provider").await.1["addresses"],
        json!([])
    );
    world.add("https://GitLab.example.com").await;
    world.add("https://example.com/gitlab").await;
    let (_, provider) = world.get(BEN, "/review/v1/provider").await;
    let addresses = json!(["https://gitlab.example.com/", "https://example.com/gitlab/"]);
    assert_eq!(
        provider,
        json!({
            "name": "GitLab", "addresses": addresses, "projects": true, "reviews": true, "graph": false,
            "discussions": true, "commits": true, "merging": true,
        })
    );

    let form = json!({ "name": " Work ", "address": "https://git.example.org" });
    let (status, _) = world
        .call(BEN, Method::PUT, "/api/servers/1", form.clone())
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, servers) = world.get(ANNA, "/api/servers").await;
    assert_eq!(
        servers[1],
        json!({ "id": 1, "name": "Work", "address": "https://git.example.org/", "accounts": 0, "account": null })
    );
    let (status, _) = world
        .call(BEN, Method::POST, "/api/servers", form.clone())
        .await;
    assert_eq!(status, StatusCode::CONFLICT);

    world
        .call(BEN, Method::DELETE, "/api/servers/1", Value::Null)
        .await;
    let (status, _) = world.call(BEN, Method::PUT, "/api/servers/1", form).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    for form in [
        json!({ "name": " \u{a0}\u{202e}", "address": "https://git.example.org" }),
        json!({ "name": "x".repeat(101), "address": "https://git.example.org" }),
        json!({ "name": "Work", "address": "http://git.example.org" }),
        json!({ "name": "Work" }),
    ] {
        let (status, answer) = world.call(ANNA, Method::POST, "/api/servers", form).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(answer["error"].is_string());
    }
    let (status, answer) = world
        .call(ANNA, Method::DELETE, "/api/servers/x", Value::Null)
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(answer["error"].is_string());
}

#[tokio::test]
async fn a_name_has_only_what_can_be_seen() {
    let world = World::new().await;
    let name = " Our\n\u{202e}Git\u{0}Lab\u{2066} 👩‍💻 ";
    let form = json!({ "name": name, "address": "https://git.example.org" });
    world.call(ANNA, Method::POST, "/api/servers", form).await;
    let (_, servers) = world.get(ANNA, "/api/servers").await;
    assert_eq!(servers[0]["name"], "Our GitLab 👩‍💻");
}

#[tokio::test]
async fn testing_says_whether_a_gitlab_answers() {
    let world = World::new().await;
    let gitlab = mock("gitlab").await;
    assert_eq!(test(&world, &gitlab).await.0, StatusCode::NO_CONTENT);

    let (status, error) = test(&world, gitlab.strip_suffix("gitlab/").unwrap()).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert!(error.contains("not as GitLab does"), "{error}");
    let page = serve(|_| axum::Router::new().fallback(async || "<html>Hello</html>")).await;
    assert!(test(&world, &page).await.1.contains("not as GitLab does"));
    let (_, error) = test(&world, "http://127.0.0.1:1").await;
    assert!(
        error.starts_with("127.0.0.1:1 can’t be reached from brxsys"),
        "{error}"
    );
    fail(&gitlab, json!({ "kind": "no_answer" })).await;
    assert_eq!(test(&world, &gitlab).await.0, StatusCode::GATEWAY_TIMEOUT);
}
