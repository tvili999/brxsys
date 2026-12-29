use serde_json::{Value, json};

use super::Client;

#[tokio::test]
async fn every_request_is_logged_with_its_user_and_without_its_token() {
    let client = Client::new();
    client.get("/api/v4/user", "mock-anna-expired").await;
    client.get("/api/v4/user?a=1&private_token=wrong", "").await;
    client.get("/api/v4/nothing", "").await;
    let path = "/api/v4/projects/101/merge_requests/1/discussions";
    let body = json!({ "body": "Hello" });
    client.call("POST", path, "mock-ben", body.clone()).await;

    let log = client.get("/mock/requests", "").await.json["requests"].take();
    assert_eq!(log.as_array().unwrap().len(), 4);
    assert_eq!(
        (&log[0]["user"], &log[0]["token"]),
        (&json!("ben"), &json!("comments"))
    );
    assert_eq!(
        (&log[0]["method"], &log[0]["path"]),
        (&json!("POST"), &json!(path))
    );
    assert_eq!(log[0]["body"], body.to_string());
    assert_eq!(
        (&log[0]["status"], &log[0]["error"]),
        (&json!(201), &json!(""))
    );
    assert_eq!(
        (&log[1]["status"], &log[1]["token"]),
        (&json!(404), &Value::Null)
    );
    assert_eq!(log[2]["path"], "/api/v4/user?a=1&private_token=…");
    assert_eq!(
        (&log[2]["user"], &log[2]["token"]),
        (&Value::Null, &json!("unknown"))
    );
    assert_eq!(
        (&log[3]["user"], &log[3]["token"]),
        (&json!("anna"), &json!("expired"))
    );
    assert!(log[3]["error"].as_str().unwrap().contains("invalid_token"));

    let clear = client
        .call("DELETE", "/mock/requests", "", Value::Null)
        .await;
    assert_eq!(clear.status, 204);
    assert_eq!(
        client.get("/mock/requests", "").await.json,
        json!({ "requests": [] })
    );
}

#[tokio::test]
async fn answers_say_how_much_of_the_rate_limit_is_left() {
    let client = Client::new();
    client.get("/api/v4/user", "mock-anna").await;
    let second = client.get("/api/v4/user", "mock-anna").await;
    assert_eq!(second.header("ratelimit-limit"), "7200");
    assert_eq!(second.header("ratelimit-observed"), "2");
    assert_eq!(second.header("ratelimit-remaining"), "7198");
    let reset: i64 = second.header("ratelimit-reset").parse().unwrap();
    assert!(reset > chrono::Utc::now().timestamp());
    // Everyone has their own.
    let other = client.get("/api/v4/user", "mock-ben").await;
    assert_eq!(other.header("ratelimit-observed"), "1");
}
