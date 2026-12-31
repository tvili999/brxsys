use axum::{
    body::Body,
    http::{Request, header},
};
use serde_json::{Value, json};

use super::{Answer, Client};

const SHOP: &str = "/api/v4/projects/101/merge_requests/1/discussions";

/// Starts a thread as ben, and gives its path and its first note's.
async fn thread(client: &Client) -> (String, String) {
    let started = client
        .call("POST", SHOP, "mock-ben", json!({ "body": "Why?" }))
        .await;
    assert_eq!(started.status, 201);
    let path = format!("{SHOP}/{}", started.json["id"].as_str().unwrap());
    let note = format!("{path}/notes/{}", started.json["notes"][0]["id"]);
    (path, note)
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
    assert_eq!(page.json[0]["notes"][0]["type"], "DiffNote");
}

#[tokio::test]
async fn a_thread_is_started_answered_and_resolved() {
    let client = Client::new();
    let (path, _) = thread(&client).await;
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

    let resolved = client
        .call(
            "PUT",
            &format!("{path}?resolved=true"),
            "mock-anna",
            Value::Null,
        )
        .await;
    assert_eq!(resolved.status, 200);
    for note in resolved.json["notes"].as_array().unwrap() {
        assert_eq!(note["resolved_by"]["username"], "anna");
        assert!(note["resolved_at"].is_string());
    }
    // It stays resolved when someone answers.
    client
        .call(
            "POST",
            &format!("{path}/notes"),
            "mock-ben",
            json!({ "body": "OK" }),
        )
        .await;
    let read = client.get(&path, "mock-ben").await;
    assert_eq!(read.json["notes"][2]["resolved"], true);
    let opened = client
        .call("PUT", &path, "mock-ben", json!({ "resolved": false }))
        .await;
    assert_eq!(opened.json["notes"][0]["resolved"], false);
    assert_eq!(opened.json["notes"][0]["resolved_by"], Value::Null);
}

#[tokio::test]
async fn only_ones_own_notes_are_edited_and_deleted() {
    let client = Client::new();
    // anna is a maintainer, who may edit everyone's. ben isn't.
    let thread_of_anna = client
        .call("POST", SHOP, "mock-anna", json!({ "body": "Mine" }))
        .await;
    let id = thread_of_anna.json["id"].as_str().unwrap();
    let note = format!(
        "{SHOP}/{id}/notes/{}",
        thread_of_anna.json["notes"][0]["id"]
    );
    let edited = client
        .call("PUT", &note, "mock-ben", json!({ "body": "x" }))
        .await;
    assert_eq!(message(&edited), (403, "403 Forbidden"));
    let deleted = client.call("DELETE", &note, "mock-ben", Value::Null).await;
    assert_eq!(message(&deleted), (403, "403 Forbidden"));

    let (path, own) = thread(&client).await;
    let edited = client
        .call("PUT", &own, "mock-ben", json!({ "body": "Why not?" }))
        .await;
    assert_eq!(edited.json["body"], "Why not?");
    let deleted = client.call("DELETE", &own, "mock-ben", Value::Null).await;
    assert_eq!(deleted.status, 204);
    let gone = client.get(&path, "mock-ben").await;
    assert_eq!(message(&gone), (404, "404 Discussion Not Found"));
}

#[tokio::test]
async fn who_isnt_in_the_project_comments_but_doesnt_resolve() {
    let client = Client::new();
    let path = "/api/v4/projects/103/merge_requests/1/discussions";
    let body = json!({ "body": "Typo" });
    let started = client.call("POST", path, "mock-cara", body.clone()).await;
    let started_path = format!("{path}/{}", started.json["id"].as_str().unwrap());
    let resolved = client
        .call(
            "PUT",
            &started_path,
            "mock-cara",
            json!({ "resolved": true }),
        )
        .await;
    assert_eq!(resolved.status, 403);
    // Reading works without a token here, but writing never does.
    assert_eq!(client.get(path, "").await.status, 200);
    assert_eq!(client.call("POST", path, "", body).await.status, 401);
}

#[tokio::test]
async fn only_members_comment_when_its_locked() {
    let client = Client::new();
    let path = "/api/v4/projects/103/merge_requests/2";
    let body = json!({ "body": "Typo" });
    let discussions = format!("{path}/discussions");
    for (token, status, level) in [
        ("mock-anna", 201, json!({ "access_level": 30 })),
        ("mock-cara", 403, Value::Null),
    ] {
        let started = client.call("POST", &discussions, token, body.clone()).await;
        assert_eq!(started.status, status);
        let read = client.get(path, token).await;
        assert_eq!(read.json["discussion_locked"], true);
        let project = client.get("/api/v4/projects/103", token).await;
        assert_eq!(project.json["permissions"]["project_access"], level);
    }
    let hidden = client.get("/api/v4/projects/101", "mock-cara").await;
    assert_eq!(message(&hidden), (404, "404 Project Not Found"));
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
    let (path, note) = thread(&client).await;
    let blank = "400 Bad request - Note {:note=>[\"can't be blank\"]}";
    let neither = "body, resolved are missing, exactly one parameter must be provided";
    let both = json!({ "body": "x", "resolved": true });
    for (method, path, body, expected) in [
        ("POST", SHOP, json!({}), "body is missing"),
        ("POST", SHOP, json!({ "body": " " }), blank),
        ("POST", SHOP, json!({ "body": {} }), "body is invalid"),
        ("POST", SHOP, json!([1]), "Problem processing message body"),
        ("PUT", &path, json!({}), "resolved is missing"),
        (
            "PUT",
            &path,
            json!({ "resolved": "?" }),
            "resolved is invalid",
        ),
        ("PUT", &note, json!({}), neither),
        ("PUT", &note, both, "body, resolved are mutually exclusive"),
    ] {
        let answer = client.call(method, path, "mock-ben", body).await;
        assert_eq!(message(&answer), (400, expected));
    }
    let missing = format!("{path}/notes/1");
    let missing = client
        .call("DELETE", &missing, "mock-ben", Value::Null)
        .await;
    assert_eq!(message(&missing), (404, "404 Note Not Found"));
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
