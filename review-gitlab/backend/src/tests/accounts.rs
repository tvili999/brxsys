use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use super::{ANNA, BEN, World, fail, mock};

#[tokio::test]
async fn shows_whose_token_it_is_to_its_user_only() {
    let gitlab = mock("").await;
    let world = World::new().await;
    world.add(&gitlab).await;
    let (status, _) = world.connect(ANNA, &gitlab, " mock-anna\n").await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, servers) = world.get(ANNA, "/api/servers").await;
    let account = &servers[0]["account"];
    assert_eq!(
        (&account["name"], &account["username"]),
        (&json!("Anna Example"), &json!("anna"))
    );
    assert_eq!(
        account["expires_at"].as_str().unwrap().len(),
        "2027-03-01".len()
    );
    let (_, servers) = world.get(BEN, "/api/servers").await;
    assert_eq!(
        (&servers[0]["accounts"], &servers[0]["account"]),
        (&json!(1), &Value::Null)
    );

    // Replaced, then removed.
    world.connect(ANNA, &gitlab, "mock-ben").await;
    let (_, servers) = world.get(ANNA, "/api/servers").await;
    assert_eq!(servers[0]["account"]["username"], "ben");
    world
        .call(BEN, Method::DELETE, "/api/servers/1/account", Value::Null)
        .await;
    let (_, servers) = world.get(ANNA, "/api/servers").await;
    assert_eq!(servers[0]["account"]["username"], "ben");
    world
        .call(ANNA, Method::DELETE, "/api/servers/1/account", Value::Null)
        .await;
    let (_, servers) = world.get(ANNA, "/api/servers").await;
    assert_eq!(servers[0]["account"], Value::Null);
}

#[tokio::test]
async fn a_token_that_wont_do_isnt_kept() {
    let gitlab = mock("").await;
    let world = World::new().await;
    world.add(&gitlab).await;
    for (token, says) in [
        ("mock-wrong", "doesn’t know this token"),
        ("mock-anna-expired", "has expired"),
        ("mock-anna-revoked", "was revoked"),
        ("mock-anna-read", "the api scope"),
        ("mock-anna-user", "the api scope"),
        ("", "isn’t a token"),
        ("two words", "isn’t a token"),
        ("glpat-ő", "isn’t a token"),
    ] {
        let (status, answer) = world.connect(ANNA, &gitlab, token).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{token}");
        assert!(
            answer["error"].as_str().unwrap().contains(says),
            "{token}: {answer}"
        );
        assert!(answer["connect"].is_null());
    }
    let (_, servers) = world.get(ANNA, "/api/servers").await;
    assert_eq!(servers[0]["account"], Value::Null);
}

#[tokio::test]
async fn an_older_server_doesnt_say_what_a_token_is() {
    let gitlab = mock("").await;
    let world = World::new().await;
    world.add(&gitlab).await;
    fail(
        &gitlab,
        json!({ "kind": "error", "status": 404, "path": "/personal_access_tokens" }),
    )
    .await;
    let (status, _) = world.connect(ANNA, &gitlab, "mock-anna").await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, servers) = world.get(ANNA, "/api/servers").await;
    assert_eq!(servers[0]["account"]["expires_at"], Value::Null);
}

#[tokio::test]
async fn a_server_removed_meanwhile_isnt_there_any_more() {
    let gitlab = mock("").await;
    let world = World::new().await;
    world.add(&gitlab).await;
    fail(&gitlab, json!({ "kind": "delay", "seconds": 0.2 })).await;
    let remove = async {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        world
            .call(BEN, Method::DELETE, "/api/servers/1", Value::Null)
            .await;
    };
    let ((status, answer), ()) = tokio::join!(world.connect(ANNA, &gitlab, "mock-anna"), remove);
    assert_eq!(status, StatusCode::NOT_FOUND);
    let error = answer["error"].as_str().unwrap();
    assert!(error.contains("isn’t set up any more"), "{error}");
}
