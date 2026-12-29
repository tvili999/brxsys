//! Folding against the fake provider, whose `fake-1` has a window of 10,000 tokens: work of more than
//! 1,000 is large.

use axum::http::StatusCode;
use serde_json::json;

use super::*;
use crate::automations::tests::Agent;

/// An agent with a file that is large work to read.
async fn agent() -> Agent {
    let agent = Agent::new().await;
    std::fs::write(agent.shared().join("fig"), "a line of the file\n".repeat(400)).unwrap();
    agent
}

/// Starts a session, working in branches or not, with its first message answered.
async fn session(agent: &Agent, text: &str, on: bool) -> i64 {
    let start = json!({
        "user": 1, "title": "s", "text": text, "model": "fake-1", "work_in_branches": on,
    });
    let (code, started) = agent.call("POST", "/automations/sessions", None, Some(start)).await;
    assert_eq!(code, StatusCode::CREATED, "{started}");
    let id = started["id"].as_i64().unwrap();
    agent.ended(id).await;
    id
}

/// Sends a message, and waits for its answer.
async fn say(agent: &Agent, id: i64, text: &str) {
    assert_eq!(agent.send(id, text).await, StatusCode::ACCEPTED);
    agent.ended(id).await;
}

async fn note(agent: &Agent, id: i64) -> Option<String> {
    sqlx::query_scalar("SELECT note FROM fold_notes WHERE session_id = ?")
        .bind(id)
        .fetch_optional(&agent.db)
        .await
        .unwrap()
}

/// Waits for the note of the open work.
async fn noted(agent: &Agent, id: i64) -> String {
    for _ in 0..500 {
        if let Some(note) = note(agent, id).await {
            return note;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("no note was written in session {id}");
}

/// Gives the background the time in which it would have written a note.
async fn settled() {
    tokio::time::sleep(Duration::from_millis(300)).await;
}

async fn set(agent: &Agent, id: i64, on: bool) {
    let body = json!({ "work_in_branches": on });
    let (code, _) = agent.call("PATCH", &format!("/sessions/{id}"), Some(1), Some(body)).await;
    assert_eq!(code, StatusCode::OK);
}

/// The session's starting point.
async fn open_from(agent: &Agent, id: i64) -> Option<i64> {
    sqlx::query_scalar("SELECT open_from FROM sessions WHERE id = ?")
        .bind(id)
        .fetch_one(&agent.db)
        .await
        .unwrap()
}

/// The open work starts at a message sent while the session works in branches, until that's turned off
/// or the session is compacted.
#[tokio::test]
async fn keeps_where_the_work_starts() {
    let agent = agent().await;
    let id = session(&agent, "end", false).await;
    assert_eq!(open_from(&agent, id).await, None);
    for clearing in ["off", "compact"] {
        set(&agent, id, true).await;
        assert_eq!(open_from(&agent, id).await, None);
        say(&agent, id, "say one").await;
        let start = open_from(&agent, id).await;
        let sent = agent.messages(id).await.iter().rev().nth(1).unwrap()["id"].as_i64();
        assert_eq!(start, sent);
        say(&agent, id, "say two").await;
        assert_eq!(open_from(&agent, id).await, start);
        if clearing == "off" {
            set(&agent, id, false).await;
        } else {
            let body = json!({ "provider": "fake", "model": "fake-1" });
            agent.call("POST", &format!("/sessions/{id}/compact"), Some(1), Some(body)).await;
            agent.ended(id).await;
        }
        assert_eq!(open_from(&agent, id).await, None, "{clearing}");
    }
}

/// Large open work gets a note, until it's no longer open.
#[tokio::test]
async fn notes_large_open_work() {
    let agent = agent().await;
    let id = session(&agent, "say hello", true).await;
    settled().await;
    assert_eq!(note(&agent, id).await, None);
    say(&agent, id, "study fig").await;
    assert_eq!(noted(&agent, id).await, "the note about: say hello");
    set(&agent, id, false).await;
    assert_eq!(note(&agent, id).await, None);
    say(&agent, id, "study fig").await;
    settled().await;
    assert_eq!(note(&agent, id).await, None);
    // Turned on, it starts with the next message.
    set(&agent, id, true).await;
    say(&agent, id, "now\nstudy fig").await;
    assert_eq!(noted(&agent, id).await, "the note about: now study fig");
}

#[test]
fn knows_what_is_large() {
    assert_eq!(threshold(Some(10_000)), 1_000);
    assert_eq!(threshold(Some(1_000_000)), 15_000);
    assert_eq!(threshold(None), 15_000);
}
