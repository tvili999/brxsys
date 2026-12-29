//! Folding against the fake provider, whose `fake-1` has a window of 10,000 tokens: work of more than
//! 1,000 is large.

use axum::http::StatusCode;
use brxsys_provider_api::MessagesRequest;
use serde_json::{Value, json};

use super::*;
use crate::automations::tests::{ASKED, Agent};

/// What a large file holds, by its topic.
fn secret(topic: &str) -> String {
    format!("the {topic} is 42")
}

/// An agent with files on some topics: reading one is large work, and `small` a small one.
async fn agent() -> Agent {
    let agent = Agent::new().await;
    for topic in ["fig", "kiwi", "plum"] {
        let content = format!("{}\n{}", secret(topic), "a line of the file\n".repeat(400));
        std::fs::write(agent.shared().join(topic), content).unwrap();
    }
    std::fs::write(agent.shared().join("small"), "little").unwrap();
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
    panic!("no note was written in session {id}: {}", folds(agent, id).await);
}

/// Gives the background the time in which it would have written a note.
async fn settled() {
    tokio::time::sleep(Duration::from_millis(300)).await;
}

async fn folds(agent: &Agent, id: i64) -> Value {
    let (code, folds) = agent.call("GET", &format!("/sessions/{id}/folds"), Some(1), None).await;
    assert_eq!(code, StatusCode::OK, "{folds}");
    folds
}

async fn count(agent: &Agent, id: i64) -> usize {
    folds(agent, id).await["folds"].as_array().unwrap().len()
}

/// What the calls about folding were for.
async fn purposes(agent: &Agent, id: i64) -> Vec<String> {
    let folds = folds(agent, id).await;
    let calls = folds["calls"].as_array().unwrap();
    calls.iter().map(|call| call["purpose"].as_str().unwrap().to_owned()).collect()
}

async fn set(agent: &Agent, id: i64, on: bool) {
    let body = json!({ "work_in_branches": on });
    let (code, _) = agent.call("PATCH", &format!("/sessions/{id}"), Some(1), Some(body)).await;
    assert_eq!(code, StatusCode::OK);
}

/// What the model was asked for the session's last reply, and all of that as text.
fn last_asked(id: i64) -> (MessagesRequest, String) {
    let name = format!("agent-session-{id}");
    let asked = ASKED.lock().unwrap();
    let last = asked.iter().rfind(|request| request.session.as_deref() == Some(&name));
    let last = last.expect("it was asked").clone();
    let text = json!(last.messages).to_string();
    (last, text)
}

/// Makes the ids of the sessions that follow start after `from`: what was asked is kept for all tests
/// together, by the session's id.
async fn own_ids(agent: &Agent, from: i64) {
    sqlx::query("INSERT INTO sessions (id, title, user_id) VALUES (?, 'before', 1)")
        .bind(from)
        .execute(&agent.db)
        .await
        .unwrap();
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

/// Going on with the work keeps it all, and moving on after that folds it from where it started.
#[tokio::test]
async fn going_on_keeps_the_work() {
    let agent = agent().await;
    own_ids(&agent, 2000).await;
    let id = session(&agent, "study fig", true).await;
    noted(&agent, id).await;
    for (text, answer) in [("fix it", "done"), ("perhaps this", "done")] {
        say(&agent, id, text).await;
        assert_eq!(count(&agent, id).await, 0, "{text}");
        let (_, asked) = last_asked(id);
        assert!(asked.contains(&secret("fig")), "{text}");
        let messages = agent.messages(id).await;
        assert_eq!(messages.last().unwrap()["content"][0]["text"], answer);
        // A new note, of all the work until now.
        assert_eq!(noted(&agent, id).await, "the note about: study fig");
    }
    say(&agent, id, "study plum").await;
    let folds = folds(&agent, id).await;
    let messages = agent.messages(id).await;
    assert_eq!(folds["folds"][0]["first_message"], messages[0]["id"]);
    let (_, asked) = last_asked(id);
    for words in ["study fig", "fix it", "perhaps this", "[Note 1"] {
        assert!(asked.contains(words), "{words}");
    }
    assert!(!asked.contains(&secret("fig")));
}

/// Off, nothing more is asked, and the model gets what it always got.
#[tokio::test]
async fn off_changes_nothing() {
    let agent = agent().await;
    own_ids(&agent, 4000).await;
    let id = session(&agent, "study fig", false).await;
    settled().await;
    say(&agent, id, "study plum").await;
    settled().await;
    assert!(purposes(&agent, id).await.is_empty());
    let (asked, text) = last_asked(id);
    assert!(text.contains(&secret("fig")) && text.contains(&secret("plum")));
    assert!(asked.tools.iter().all(|tool| tool.name != "work_read"));
    assert_eq!(asked.messages.len(), 7);

    // Turned on, the work before the next message isn't folded.
    set(&agent, id, true).await;
    say(&agent, id, "study kiwi").await;
    assert_eq!(noted(&agent, id).await, "the note about: study kiwi");
    say(&agent, id, "study plum").await;
    let (asked, text) = last_asked(id);
    assert!(text.contains(&secret("fig")) && !text.contains(&secret("kiwi")));
    assert!(asked.tools.iter().any(|tool| tool.name == "work_read"));

    // Turned off, the open work stays as it is, and what's folded stays folded and readable.
    noted(&agent, id).await;
    set(&agent, id, false).await;
    assert_eq!(note(&agent, id).await, None);
    say(&agent, id, "say bye").await;
    settled().await;
    let (asked, text) = last_asked(id);
    assert_eq!(count(&agent, id).await, 1);
    assert!(text.contains(&secret("plum")) && !text.contains(&secret("kiwi")));
    assert!(asked.tools.iter().any(|tool| tool.name == "work_read"));
}

/// A message that comes before the note is ready doesn't wait, and one whose question isn't answered
/// waits a few seconds at most. Neither loses anything.
#[tokio::test]
async fn never_holds_a_message_up() {
    let agent = agent().await;
    own_ids(&agent, 5000).await;
    let id = session(&agent, "endless\nstudy fig", true).await;
    settled().await;
    let started = Instant::now();
    say(&agent, id, "say hi").await;
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(purposes(&agent, id).await.is_empty(), "the note was given up");
    assert!(last_asked(id).1.contains(&secret("fig")));

    let id = session(&agent, "study fig", true).await;
    noted(&agent, id).await;
    let started = Instant::now();
    say(&agent, id, "slowly now").await;
    assert!(started.elapsed() < DECISION_TIMEOUT + Duration::from_secs(1));
    assert!(last_asked(id).1.contains(&secret("fig")));
    assert_eq!(count(&agent, id).await, 0);
    assert_eq!(noted(&agent, id).await, "the note about: study fig");

    // Stopped while it waits: the message stays, and the next one can still fold.
    assert_eq!(agent.send(id, "slowly again").await, StatusCode::ACCEPTED);
    tokio::time::sleep(Duration::from_millis(100)).await;
    agent.call("POST", &format!("/sessions/{id}/stop"), Some(1), None).await;
    assert_eq!(agent.ended(id).await["last_end"], "stopped");
    noted(&agent, id).await;
    say(&agent, id, "study plum").await;
    let (_, asked) = last_asked(id);
    assert_eq!(count(&agent, id).await, 1);
    assert!(asked.contains("slowly again") && !asked.contains(&secret("fig")));
}

#[test]
fn reads_the_answers() {
    for answer in ["MOVED_ON", " **moved_on**.\n"] {
        assert!(moved_on(answer), "{answer}");
    }
    for answer in ["GOES_ON", "", "MOVED_ON or GOES_ON", "Not MOVED_ON"] {
        assert!(!moved_on(answer), "{answer}");
    }
    assert_eq!(threshold(Some(10_000)), 1_000);
    assert_eq!(threshold(Some(1_000_000)), 15_000);
    assert_eq!(threshold(None), 15_000);
    assert_eq!(lowest(Some(&[Effort::High, Effort::Medium])), Some(Effort::Medium));
    assert_eq!(lowest(Some(&[])), None);
}
