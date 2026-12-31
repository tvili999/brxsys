use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::time::timeout;

use super::Client;

const DISCUSSIONS: &str = "/api/v4/projects/101/merge_requests/1/discussions";

/// Switches a failure on, and gives its path for switching it off.
async fn fail(client: &Client, failure: Value) -> String {
    let answer = client.call("POST", "/mock/failures", "", failure).await;
    assert_eq!(answer.status, 201);
    format!("/mock/failures/{}", answer.json["id"])
}

async fn status(client: &Client) -> u16 {
    client
        .get("/api/v4/user", "mock-anna")
        .await
        .status
        .as_u16()
}

async fn threads(client: &Client) -> String {
    let all = client.get(DISCUSSIONS, "mock-anna").await;
    all.header("x-total").to_owned()
}

#[tokio::test]
async fn errors_are_switched_on_and_off() {
    let client = Client::new();
    let failure = fail(&client, json!({ "kind": "error", "status": 500 })).await;
    let failed = client.get("/api/v4/user", "mock-anna").await;
    assert_eq!(failed.status, 500);
    assert_eq!(
        failed.json,
        json!({ "message": "500 Internal Server Error" })
    );
    let on = client.get("/mock/failures", "").await;
    assert_eq!(on.json["failures"][0]["kind"], "error");

    assert_eq!(
        client
            .call("DELETE", &failure, "", Value::Null)
            .await
            .status,
        204
    );
    assert_eq!(status(&client).await, 200);
    assert_eq!(
        client
            .call("DELETE", &failure, "", Value::Null)
            .await
            .status,
        404
    );

    fail(&client, json!({ "kind": "error", "status": 502 })).await;
    let page = client.get("/api/v4/user", "mock-anna").await;
    assert_eq!(
        (page.status.as_u16(), page.header("content-type")),
        (502, "text/html")
    );
    client
        .call("DELETE", "/mock/failures", "", Value::Null)
        .await;
    assert_eq!(status(&client).await, 200);
}

#[tokio::test]
async fn a_failure_can_be_for_some_requests_only() {
    let client = Client::new();
    let failure = json!({
        "kind": "error", "status": 503, "method": "post", "path": "/discussions", "user": "ben",
        "times": 1,
    });
    fail(&client, failure).await;
    let body = json!({ "body": "Hi" });
    assert_eq!(client.get(DISCUSSIONS, "mock-ben").await.status, 200);
    let others = client
        .call("POST", DISCUSSIONS, "mock-anna", body.clone())
        .await;
    assert_eq!(others.status, 201);
    let before = threads(&client).await;
    let failed = client
        .call("POST", DISCUSSIONS, "mock-ben", body.clone())
        .await;
    assert_eq!(failed.status, 503);
    assert_eq!(threads(&client).await, before);
    let again = client.call("POST", DISCUSSIONS, "mock-ben", body).await;
    assert_eq!(again.status, 201);
}

#[tokio::test]
async fn no_answer_comes_until_the_client_gives_up() {
    let client = Client::new();
    fail(&client, json!({ "kind": "no_answer", "times": 1 })).await;
    let short = Duration::from_millis(50);
    assert!(timeout(short, status(&client)).await.is_err());
    let log = client.get("/mock/requests", "").await.json;
    assert_eq!(log["requests"][0]["gave_up"], true);
    assert_eq!(log["requests"][0]["status"], Value::Null);
    assert_eq!(status(&client).await, 200);
}

#[tokio::test]
async fn a_late_answer_is_for_a_request_that_was_carried_out() {
    let client = Client::new();
    let before: u32 = threads(&client).await.parse().unwrap();
    fail(
        &client,
        json!({ "kind": "delay", "seconds": 0.2, "method": "POST" }),
    )
    .await;
    let since = Instant::now();
    let body = json!({ "body": "Hi" });
    let late = client
        .call("POST", DISCUSSIONS, "mock-ben", body.clone())
        .await;
    assert_eq!(late.status, 201);
    assert!(since.elapsed() >= Duration::from_millis(200));
    let short = Duration::from_millis(50);
    let given_up = client.call("POST", DISCUSSIONS, "mock-ben", body);
    assert!(timeout(short, given_up).await.is_err());
    assert_eq!(threads(&client).await, (before + 2).to_string());
}

#[tokio::test]
async fn a_rate_limit_refuses_what_is_over_it() {
    let client = Client::new();
    let limit = json!({ "kind": "rate_limit", "limit": 1, "seconds": 1 });
    let failure = fail(&client, limit).await;
    let first = client.get("/api/v4/user", "mock-anna").await;
    assert_eq!(
        (first.status.as_u16(), first.header("ratelimit-remaining")),
        (200, "0")
    );
    let second = client.get("/api/v4/user", "mock-anna").await;
    assert_eq!(second.status, 429);
    assert_eq!(second.header("retry-after"), "1");
    assert_eq!(second.header("ratelimit-limit"), "1");
    tokio::time::sleep(Duration::from_millis(1100)).await;
    assert_eq!(status(&client).await, 200);
    client.call("DELETE", &failure, "", Value::Null).await;
    assert_eq!([status(&client).await, status(&client).await], [200, 200]);
}

#[tokio::test]
async fn failures_that_cant_be_are_refused() {
    let client = Client::new();
    for failure in [
        json!({ "kind": "fire" }),
        json!({ "kind": "error" }),
        json!({ "kind": "error", "status": 200 }),
        json!({ "kind": "delay", "seconds": -1 }),
        json!({ "kind": "rate_limit", "seconds": 0 }),
        json!({ "kind": "no_answer", "times": 0 }),
        Value::Null,
    ] {
        let answer = client
            .call("POST", "/mock/failures", "", failure.clone())
            .await;
        assert_eq!(answer.status, 400, "{failure}");
        assert!(answer.json["error"].is_string());
    }
}
