use axum::{
    body::Body,
    http::{Request, header},
};
use serde_json::{Value, json};

use super::{Answer, Client};

const SHOP: &str = "/api/v4/projects/101/merge_requests/1/discussions";

/// Starts a thread as ben, and gives its path.
async fn thread(client: &Client) -> String {
    let started = client
        .call("POST", SHOP, "mock-ben", json!({ "body": "Why?" }))
        .await;
    assert_eq!(started.status, 201);
    format!("{SHOP}/{}", started.json["id"].as_str().unwrap())
}

fn message(answer: &Answer) -> (u16, &str) {
    let text = answer.json["message"].as_str();
    let text = text.or(answer.json["error"].as_str()).unwrap_or_default();
    (answer.status.as_u16(), text)
}

#[tokio::test]
async fn discussions_come_in_pages() {
    let client = Client::new();
    let path = "/api/v4/projects/101/merge_requests/3/discussions?per_page=100&page=2";
    let page = client.get(path, "mock-anna-read").await;
    assert_eq!(page.header("x-total"), "130");
    assert_eq!(page.json.as_array().unwrap().len(), 30);
    assert_eq!(page.json[0]["notes"][0]["type"], "DiscussionNote");
}

#[tokio::test]
async fn a_thread_is_started_and_answered() {
    let client = Client::new();
    let path = thread(&client).await;
    let reply = client
        .call(
            "POST",
            &format!("{path}/notes"),
            "mock-anna",
            json!({ "body": "Because." }),
        )
        .await;
    assert_eq!(reply.status, 201);
    assert_eq!(reply.json["type"], "DiscussionNote");
    assert_eq!(reply.json["author"]["username"], "anna");
    assert_eq!(reply.json["resolved"], false);
}

#[tokio::test]
async fn a_token_that_only_reads_cant_comment() {
    let client = Client::new();
    let answer = client
        .call("POST", SHOP, "mock-anna-read", json!({ "body": "x" }))
        .await;
    assert_eq!(answer.status, 403);
    assert_eq!(answer.json["error"], "insufficient_scope");
    assert_eq!(answer.json["scope"], "api");
}

#[tokio::test]
async fn bad_calls_are_refused_in_gitlabs_form() {
    let client = Client::new();
    let blank = "400 Bad request - Note {:note=>[\"can't be blank\"]}";
    for (method, path, body, expected) in [
        ("POST", SHOP, json!({}), "body is missing"),
        ("POST", SHOP, json!({ "body": " " }), blank),
        ("POST", SHOP, json!({ "body": {} }), "body is invalid"),
        ("POST", SHOP, json!([1]), "Problem processing message body"),
    ] {
        let answer = client.call(method, path, "mock-ben", body).await;
        assert_eq!(message(&answer), (400, expected));
    }
}

#[tokio::test]
async fn a_comment_becomes_a_thread_and_a_system_note_doesnt() {
    let client = Client::new();
    let all = client.get(SHOP, "mock-ben").await.json;
    let (system, comment) = (&all[0], &all[1]);
    assert_eq!(system["notes"][0]["system"], true);
    assert_eq!(comment["individual_note"], true);
    assert_eq!(comment["notes"][0]["type"], Value::Null);
    let notes = |of: &Value| format!("{SHOP}/{}/notes", of["id"].as_str().unwrap());
    let body = json!({ "body": "Thanks" });
    let refused = client
        .call("POST", &notes(system), "mock-anna", body.clone())
        .await;
    assert_eq!(refused.status, 400);
    client
        .call("POST", &notes(comment), "mock-anna", body)
        .await;
    let all = client.get(SHOP, "mock-ben").await.json;
    assert_eq!(all[1]["individual_note"], false);
    assert_eq!(all[1]["notes"][0]["type"], "DiscussionNote");
}

#[tokio::test]
async fn forms_are_read_like_json() {
    let client = Client::new();
    let multipart =
        "--x\r\nContent-Disposition: form-data; name=\"body\"\r\n\r\nHi & bye\r\n--x--\r\n";
    for (kind, body) in [
        ("application/x-www-form-urlencoded", "body=Hi+%26+bye"),
        ("multipart/form-data; boundary=x", multipart),
        ("application/json; charset=utf-8", r#"{"body": "Hi & bye"}"#),
    ] {
        let request = Request::post(SHOP)
            .header("PRIVATE-TOKEN", "mock-anna")
            .header(header::CONTENT_TYPE, kind)
            .body(Body::from(body))
            .unwrap();
        let answer = client.send(request).await;
        assert_eq!(answer.json["notes"][0]["body"], "Hi & bye", "{kind}");
    }
}
