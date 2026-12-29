//! The open work against the fake provider.

use axum::http::StatusCode;
use serde_json::json;

use crate::automations::tests::Agent;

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
    let agent = Agent::new().await;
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
