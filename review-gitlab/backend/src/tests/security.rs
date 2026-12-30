use std::sync::PoisonError;

use axum::{
    Router,
    http::{Method, StatusCode, Uri},
    response::{IntoResponse, Redirect},
};
use serde_json::{Value, json};

use super::{ANNA, BEN, LOG, SHOP, World, arrived, control, mock, serve};

#[tokio::test]
async fn answers_only_people() {
    let world = World::new().await;
    let for_user = [
        ("x-brxsys-user", "1"),
        ("x-brxsys-source-pkg", "agent"),
        ("x-brxsys-for-user", "1"),
    ];
    for (method, path) in [
        (Method::GET, "/review/v1/provider"),
        (Method::GET, "/review/v1/review?url=x"),
        (Method::GET, "/review/v1/files?url=x&version=1"),
        (Method::GET, "/review/v1/commits?url=x&version=1"),
        (Method::GET, "/review/v1/commits/1?url=x"),
        (Method::GET, "/review/v1/commits/1/files?url=x"),
        (Method::GET, "/review/v1/discussions?url=x"),
        (Method::POST, "/review/v1/discussions?url=x"),
        (Method::PUT, "/review/v1/discussions/1?url=x"),
        (Method::POST, "/review/v1/discussions/1/comments?url=x"),
        (Method::PUT, "/review/v1/discussions/1/comments/1?url=x"),
        (Method::DELETE, "/review/v1/discussions/1/comments/1?url=x"),
        (Method::GET, "/review/v1/merging?url=x"),
        (Method::PUT, "/review/v1/merge?url=x"),
        (Method::PUT, "/review/v1/rebase?url=x"),
        (Method::GET, "/review/v1/projects?host=x"),
        (Method::GET, "/review/v1/project?url=x"),
        (Method::GET, "/review/v1/reviews?url=x&state=open"),
        (Method::GET, "/api/servers"),
        (Method::POST, "/api/servers"),
        (Method::POST, "/api/servers/test"),
        (Method::PUT, "/api/servers/1"),
        (Method::DELETE, "/api/servers/1"),
        (Method::PUT, "/api/servers/1/account"),
        (Method::DELETE, "/api/servers/1/account"),
    ] {
        let (status, _) = world
            .send(method.clone(), path, &for_user, Value::Null)
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}");
        for nobody in [&[][..], &[("x-brxsys-source-pkg", "agent")]] {
            let (status, _) = world.send(method.clone(), path, nobody, Value::Null).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {path}");
        }
    }
}

#[tokio::test]
async fn a_token_goes_only_to_the_address_its_user_saw() {
    let (old, new) = (mock("").await, mock("").await);
    let world = World::connected(&old).await;
    let form = json!({ "name": "Example", "address": new });
    world.call(BEN, Method::PUT, "/api/servers/1", form).await;
    control(&old, Method::DELETE, "requests", Value::Null).await;

    // Anna's page still has the old address.
    let (status, answer) = world.connect(ANNA, &old, "mock-anna").await;
    assert_eq!(status, StatusCode::CONFLICT, "{answer}");
    let (status, answer) = world.review(ANNA, &format!("{new}{SHOP}")).await;
    assert_eq!(
        (status, &answer["connect"]),
        (StatusCode::FORBIDDEN, &json!("/connect?server=1"))
    );
    let (status, _) = world.files(BEN, &format!("{new}{SHOP}"), "").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = world.review(ANNA, &format!("{old}{SHOP}")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(arrived(&new).await.is_empty());
    assert!(arrived(&old).await.is_empty());

    world.connect(ANNA, &new, "mock-anna").await;
    assert_eq!(
        world.review(ANNA, &format!("{new}{SHOP}")).await.0,
        StatusCode::OK
    );
}

/// A server that has the user, and leads elsewhere for everything else.
async fn leading_to(to: impl Fn(&str, &Uri) -> String + Clone + Send + Sync + 'static) -> String {
    serve(|address| {
        let address = address.to_owned();
        Router::new().fallback(async move |uri: Uri| match uri.path() {
            "/api/v4/user" => {
                axum::Json(json!({ "id": 11, "username": "anna", "name": "Anna" })).into_response()
            }
            "/api/v4/personal_access_tokens/self" => {
                axum::Json(json!({ "scopes": ["api"] })).into_response()
            }
            "/api/v4/moved" => axum::Json(json!([])).into_response(),
            _ => Redirect::permanent(&to(&address, &uri)).into_response(),
        })
    })
    .await
}

#[tokio::test]
async fn a_token_doesnt_follow_to_another_address() {
    let elsewhere = mock("").await;
    for to in [
        elsewhere.clone(),
        elsewhere.replace("http://", "//"),
        // Within the host, but not in its API.
        "/users/sign_in".into(),
        "/api/v4/../../users/sign_in".into(),
    ] {
        let there = to.clone();
        let server = leading_to(move |_, _| there.clone()).await;
        let world = World::new().await;
        world.add(&server).await;
        assert_eq!(
            world.connect(ANNA, &server, "mock-anna").await.0,
            StatusCode::NO_CONTENT
        );
        let (status, answer) = world.review(ANNA, &format!("{server}{SHOP}")).await;
        assert_eq!(status, StatusCode::BAD_GATEWAY, "{to}");
        assert!(
            answer["error"].as_str().unwrap().contains("leads on to"),
            "{to}: {answer}"
        );
    }
    assert!(arrived(&elsewhere).await.is_empty());
}

#[tokio::test]
async fn follows_a_renamed_project_in_the_same_api() {
    let server = leading_to(|address, _| format!("{address}api/v4/moved")).await;
    let world = World::new().await;
    world.add(&server).await;
    world.connect(ANNA, &server, "mock-anna").await;
    let (status, answer) = world.files(ANNA, &format!("{server}{SHOP}"), "").await;
    assert_eq!((status, &answer["files"]), (StatusCode::OK, &json!([])));

    let server = leading_to(|address, uri| format!("{address}{}", &uri.path()[1..])).await;
    let world = World::new().await;
    world.add(&server).await;
    world.connect(ANNA, &server, "mock-anna").await;
    let (status, _) = world.review(ANNA, &format!("{server}{SHOP}")).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "round in circles");
}

#[tokio::test]
async fn links_only_to_the_server() {
    let own = "a/renamed/-/merge_requests/1";
    for (said, linked) in [
        ("{server}a/renamed/-/merge_requests/1", own),
        ("javascript:alert(1)//a/b/-/merge_requests/1", SHOP),
        ("data:text/html,<script>alert(1)</script>", SHOP),
        ("https://example.org/a/b/-/merge_requests/1", SHOP),
        ("//example.org/a/b/-/merge_requests/1", SHOP),
        ("{server}users/sign_out", SHOP),
        ("", SHOP),
    ] {
        let server = serve(|address| {
            let said = said.replace("{server}", address);
            Router::new().fallback(async move || {
                // Enough for the user, the token and the merge request.
                axum::Json(json!({
                    "id": 11, "username": "anna", "name": "Anna", "scopes": ["api"],
                    "iid": 1, "title": "Example", "state": "opened", "web_url": said,
                    "source_branch": "a", "target_branch": "main",
                }))
            })
        })
        .await;
        let world = World::new().await;
        world.add(&server).await;
        world.connect(ANNA, &server, "mock-anna").await;
        let (status, answer) = world.review(ANNA, &format!("{server}{SHOP}")).await;
        assert_eq!(status, StatusCode::OK, "{said}: {answer}");
        assert_eq!(answer["url"], format!("{server}{linked}"), "{said}");
    }
}

/// `World::send` looks for tokens in every answer of every test.
#[tokio::test]
async fn no_log_has_a_token() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    for token in [
        "mock-anna-expired",
        "mock-anna-user",
        "mock-wrong",
        "mock-\u{e9}",
    ] {
        world.connect(ANNA, &gitlab, token).await;
    }
    // Bodies of a wrong form, which an error could quote.
    let account = "/api/servers/1/account";
    for body in [
        json!("mock-anna"),
        json!({ "token": ["mock-anna"] }),
        json!({ "address": 1, "token": "mock-anna" }),
    ] {
        let (status, _) = world.call(ANNA, Method::PUT, account, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    world.files(ANNA, &format!("{gitlab}{SHOP}"), "").await;
    let log = LOG.lock().unwrap_or_else(PoisonError::into_inner);
    let log = String::from_utf8_lossy(&log);
    assert!(log.contains("/api/servers/1/account"), "nothing was logged");
    let line = log.lines().find(|line| line.contains("mock-"));
    assert_eq!(line, None);
}
