//! Folding against the fake provider, whose `fake-1` has a window of 10,000 tokens: work of more than
//! 1,000 is large.

use axum::http::StatusCode;
use brxsys_provider_api::MessagesRequest;
use brxsys_tool_api::Content;
use serde_json::{Value, json};

use super::*;
use crate::{agents, automations::tests::Agent, tools::Caller};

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

/// Waits for the note of the open work, as long as `Agent::ended` does for a run.
async fn noted(agent: &Agent, id: i64) -> String {
    for _ in 0..2000 {
        if let Some(note) = note(agent, id).await {
            return note;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("no note was written in session {id}: {}", folds(agent, id).await);
}

/// Whether the model was asked something on the side that has these words.
fn was_asked(agent: &Agent, words: &str) -> bool {
    let asked = agent.asked.lock().unwrap();
    let mut last = asked.iter().filter_map(|request| request.messages.last());
    last.any(|message| message.text().contains(words))
}

/// Waits until it is.
async fn until_asked(agent: &Agent, words: &str) {
    for _ in 0..2000 {
        if was_asked(agent, words) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the model wasn't asked: {words}");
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
fn last_asked(agent: &Agent, id: i64) -> (MessagesRequest, String) {
    let name = format!("agent-session-{id}");
    let asked = agent.asked.lock().unwrap();
    let last = asked.iter().rfind(|request| request.session.as_deref() == Some(&name));
    let last = last.expect("it was asked").clone();
    let text = json!(last.messages).to_string();
    (last, text)
}

/// Starts a subagent as the session's run would; its session.
async fn subagent(agent: &Agent, parent: i64, prompt: &str) -> i64 {
    let context = agent.state.run_context();
    let caller = Caller {
        session: parent,
        user: 1,
        unattended: false,
        provider: "fake",
        model: "fake-1",
        effort: None,
        call: "call-agents",
        context: &context,
    };
    let input = json!({ "title": "job", "prompt": prompt, "model": "fake-1" });
    let output = agents::call(&caller, "start", input).await;
    let [Content::Text { text }] = &output.content[..] else { panic!("{output:?}") };
    serde_json::from_str::<Value>(text).unwrap()["id"].as_i64().unwrap()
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

/// Two large works about different things: the first is folded when the second is asked for, and what
/// was before it stays as it was.
#[tokio::test]
async fn folds_when_the_topic_moves_on() {
    let agent = agent().await;
    let id = session(&agent, "say hello", true).await;
    say(&agent, id, "a new topic\nstudy fig").await;
    assert_eq!(noted(&agent, id).await, "the note about: a new topic study fig");
    assert_eq!(count(&agent, id).await, 0);
    let (before, _) = last_asked(&agent, id);

    say(&agent, id, "study plum").await;
    let folds = folds(&agent, id).await;
    let messages = agent.messages(id).await;
    let fold = &folds["folds"][0];
    let at = |message: i64| messages.iter().position(|m| m["id"] == message).unwrap();
    let first = at(fold["first_message"].as_i64().unwrap());
    assert_eq!(messages[first]["content"][0]["text"], "a new topic\nstudy fig");
    let last = at(fold["last_message"].as_i64().unwrap());
    assert_eq!(messages[last]["content"][0]["text"], "studied fig");
    assert!(fold["tokens_before"].as_i64() > Some(1_000), "{fold}");
    assert!(fold["tokens_after"].as_i64() < Some(250), "{fold}");
    assert_eq!((&fold["number"], &fold["can_unfold"]), (&json!(1), &json!(true)));
    let decided = folds["calls"].as_array().unwrap().iter().find(|call| call["purpose"] == "decide").unwrap();
    assert_eq!(decided["answer"], "MOVED_ON");
    assert!(decided["usage"]["cache_read"].as_u64() > Some(0), "{decided}");

    let (asked, text) = last_asked(&agent, id);
    assert_eq!((&asked.system, &asked.tools), (&before.system, &before.tools));
    let base = before.messages.iter().position(|m| m.text().ends_with("study fig")).unwrap();
    assert_eq!(asked.messages[..=base], before.messages[..=base]);
    assert_eq!(asked.messages[base + 1].text(), "studied fig");
    let note = asked.messages[base + 2].text();
    assert!(note.starts_with("[Note 1, of folded work."), "{note}");
    assert!(note.contains("the note about: a new topic") && note.ends_with("study plum"), "{note}");
    assert!(!text.contains(&secret("fig")) && text.contains(&secret("plum")));
    // The page and `sessions_read` still have all of it.
    assert!(json!(messages).to_string().contains(&secret("fig")));

    // And on: the second work folds by itself, the first stays as it was.
    noted(&agent, id).await;
    say(&agent, id, "say bye").await;
    let (later, text) = last_asked(&agent, id);
    assert_eq!(count(&agent, id).await, 2);
    assert!(!text.contains(&secret("plum")) && text.contains("[Note 2, of folded work."));
    assert_eq!(later.messages[..base + 2], asked.messages[..base + 2]);
}

/// Going on with the work keeps it all, and moving on after that folds it from where it started.
#[tokio::test]
async fn going_on_keeps_the_work() {
    let agent = agent().await;
    let id = session(&agent, "study fig", true).await;
    noted(&agent, id).await;
    for (text, answer) in [("fix it", "done"), ("perhaps this", "done")] {
        say(&agent, id, text).await;
        assert_eq!(count(&agent, id).await, 0, "{text}");
        let (_, asked) = last_asked(&agent, id);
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
    let (_, asked) = last_asked(&agent, id);
    for words in ["study fig", "fix it", "perhaps this", "[Note 1"] {
        assert!(asked.contains(words), "{words}");
    }
    assert!(!asked.contains(&secret("fig")));
}

/// Small work isn't folded, and joins the base when what follows is about something else.
#[tokio::test]
async fn small_work_joins_the_base() {
    let agent = agent().await;
    let id = session(&agent, "study small", true).await;
    say(&agent, id, "say hello").await;
    settled().await;
    assert!(purposes(&agent, id).await.is_empty(), "ordinary chats cost no calls");
    say(&agent, id, "a new topic\nstudy fig").await;
    assert_eq!(noted(&agent, id).await, "the note about: a new topic study fig");
    assert_eq!(purposes(&agent, id).await, ["start", "note"]);
    say(&agent, id, "say bye").await;
    let (_, asked) = last_asked(&agent, id);
    assert!(asked.contains("little") && !asked.contains(&secret("fig")));

    // Small work that the large one goes on with is folded with it.
    let id = session(&agent, "study small", true).await;
    say(&agent, id, "study fig").await;
    assert_eq!(noted(&agent, id).await, "the note about: study small");
    say(&agent, id, "say bye").await;
    let (_, asked) = last_asked(&agent, id);
    assert!(!asked.contains("little") && !asked.contains(&secret("fig")));
}

/// Off, nothing more is asked, and the model gets what it always got.
#[tokio::test]
async fn off_changes_nothing() {
    let agent = agent().await;
    let id = session(&agent, "study fig", false).await;
    settled().await;
    say(&agent, id, "study plum").await;
    settled().await;
    assert!(purposes(&agent, id).await.is_empty());
    let (asked, text) = last_asked(&agent, id);
    assert!(text.contains(&secret("fig")) && text.contains(&secret("plum")));
    assert!(asked.tools.iter().all(|tool| tool.name != "work_read"));
    assert_eq!(asked.messages.len(), 7);

    // Turned on, the work before the next message isn't folded.
    set(&agent, id, true).await;
    say(&agent, id, "study kiwi").await;
    assert_eq!(noted(&agent, id).await, "the note about: study kiwi");
    say(&agent, id, "study plum").await;
    let (asked, text) = last_asked(&agent, id);
    assert!(text.contains(&secret("fig")) && !text.contains(&secret("kiwi")));
    assert!(asked.tools.iter().any(|tool| tool.name == "work_read"));

    // Turned off, the open work stays as it is, and what's folded stays folded and readable.
    noted(&agent, id).await;
    set(&agent, id, false).await;
    assert_eq!(note(&agent, id).await, None);
    say(&agent, id, "say bye").await;
    settled().await;
    let (asked, text) = last_asked(&agent, id);
    assert_eq!(count(&agent, id).await, 1);
    assert!(text.contains(&secret("plum")) && !text.contains(&secret("kiwi")));
    assert!(asked.tools.iter().any(|tool| tool.name == "work_read"));
}

/// A message that comes before the note is ready doesn't wait, and one whose question isn't answered
/// waits a few seconds at most. Neither loses anything.
///
/// How long the rest of a run takes depends on the machine, mostly on its disk, so nothing here has to be
/// done within a tight time. A run that waits for the model without end fails in `Agent::ended`, which
/// gives up after 20 seconds or more.
#[tokio::test]
async fn never_holds_a_message_up() {
    let agent = agent().await;
    let id = session(&agent, "endless\nstudy fig", true).await;
    until_asked(&agent, "Write the note").await;
    assert_eq!(agent.send(id, "say hi").await, StatusCode::ACCEPTED);
    let writing = agent.state.runs.folding.lock().unwrap().contains_key(&id);
    assert!(!writing, "the note is given up before the run starts, so it can't wait for it");
    agent.ended(id).await;
    assert!(!was_asked(&agent, "<message>"), "without a note there's no question to wait for");
    assert!(purposes(&agent, id).await.is_empty(), "the note was given up");
    assert!(last_asked(&agent, id).1.contains(&secret("fig")));

    let id = session(&agent, "study fig", true).await;
    noted(&agent, id).await;
    let started = Instant::now();
    say(&agent, id, "slowly now").await;
    assert!(started.elapsed() >= DECISION_TIMEOUT, "it waited for the answer");
    assert!(last_asked(&agent, id).1.contains(&secret("fig")));
    assert_eq!(count(&agent, id).await, 0);
    assert_eq!(noted(&agent, id).await, "the note about: study fig");

    // Stopped while it waits: the message stays, and the next one can still fold.
    assert_eq!(agent.send(id, "slowly again").await, StatusCode::ACCEPTED);
    until_asked(&agent, "slowly again").await;
    agent.call("POST", &format!("/sessions/{id}/stop"), Some(1), None).await;
    assert_eq!(agent.ended(id).await["last_end"], "stopped");
    noted(&agent, id).await;
    say(&agent, id, "study plum").await;
    let (_, asked) = last_asked(&agent, id);
    assert_eq!(count(&agent, id).await, 1);
    assert!(asked.contains("slowly again") && !asked.contains(&secret("fig")));
}

/// A compaction works from the folded conversation, and what's said after it starts anew.
#[tokio::test]
async fn a_compaction_starts_anew() {
    let agent = agent().await;
    let id = session(&agent, "study fig", true).await;
    noted(&agent, id).await;
    say(&agent, id, "study plum").await;
    noted(&agent, id).await;
    let body = json!({ "provider": "fake", "model": "fake-1" });
    let (code, _) = agent.call("POST", &format!("/sessions/{id}/compact"), Some(1), Some(body)).await;
    assert_eq!(code, StatusCode::OK);
    agent.ended(id).await;
    assert_eq!(note(&agent, id).await, None);
    let unfold = format!("/sessions/{id}/folds/1/unfold");
    assert_eq!(folds(&agent, id).await["folds"][0]["can_unfold"], false);
    assert_eq!(agent.call("POST", &unfold, Some(1), None).await.0, StatusCode::CONFLICT);

    say(&agent, id, "study kiwi").await;
    assert_eq!(noted(&agent, id).await, "the note about: study kiwi");
    say(&agent, id, "say bye").await;
    let (asked, text) = last_asked(&agent, id);
    assert!(asked.messages[0].text().starts_with("[This conversation was compacted"));
    assert!(text.contains("[Note 2") && !text.contains(&secret("kiwi")));
}

/// Unfolded, the model gets the whole part again, and it isn't folded again.
#[tokio::test]
async fn unfolds() {
    let agent = agent().await;
    let id = session(&agent, "study fig", true).await;
    noted(&agent, id).await;
    say(&agent, id, "count").await;
    let used = async || sessions::context_size(&agent.db, id).await.unwrap().used.unwrap();
    let before = used().await;
    let fold = folds(&agent, id).await["folds"][0].clone();
    let unfold = format!("/sessions/{id}/folds/1/unfold");
    assert_eq!(agent.call("POST", &unfold, Some(2), None).await.0, StatusCode::NOT_FOUND);

    assert_eq!(agent.send(id, "hang").await, StatusCode::ACCEPTED);
    assert_eq!(agent.call("POST", &unfold, Some(1), None).await.0, StatusCode::CONFLICT);
    agent.call("POST", &format!("/sessions/{id}/stop"), Some(1), None).await;
    agent.ended(id).await;

    let (code, size) = agent.call("POST", &unfold, Some(1), None).await;
    assert_eq!(code, StatusCode::OK, "{size}");
    let saved = fold["tokens_before"].as_i64().unwrap() - fold["tokens_after"].as_i64().unwrap();
    assert_eq!(used().await, before + saved);
    assert_eq!(count(&agent, id).await, 0);
    assert_eq!(agent.call("POST", &unfold, Some(1), None).await.0, StatusCode::NOT_FOUND);
    say(&agent, id, "study plum").await;
    assert!(last_asked(&agent, id).1.contains(&secret("fig")));
    noted(&agent, id).await;
    say(&agent, id, "say bye").await;
    let (_, asked) = last_asked(&agent, id);
    assert!(asked.contains(&secret("fig")) && !asked.contains(&secret("plum")));
    assert_eq!(folds(&agent, id).await["folds"][0]["number"], 2);
}

/// The note, the folds and the starting point are in the database: a restart loses none.
#[tokio::test]
async fn survives_a_restart() {
    let mut agent = agent().await;
    let id = session(&agent, "study fig", true).await;
    noted(&agent, id).await;
    let restart = |agent: &mut Agent| {
        agent.state.runs = Default::default();
        agent.router = crate::app(agent.state.clone(), None);
    };
    restart(&mut agent);
    say(&agent, id, "study plum").await;
    noted(&agent, id).await;
    restart(&mut agent);
    say(&agent, id, "say bye").await;
    let (_, asked) = last_asked(&agent, id);
    assert_eq!(count(&agent, id).await, 2);
    assert!(!asked.contains(&secret("fig")) && !asked.contains(&secret("plum")));
}

/// A UI that waits for an answer keeps the work open; its answer goes on with it, and it stays known
/// after folding.
#[tokio::test]
async fn an_open_ui_keeps_the_work_open() {
    let agent = agent().await;
    let id = session(&agent, "study fig", true).await;
    noted(&agent, id).await;
    let input = r#"{"ui":"showy/form","params":{"question":"ok?"}}"#;
    say(&agent, id, &format!("ask about it\nui {input}")).await;
    settled().await;
    assert_eq!(note(&agent, id).await, None);
    let (_, uis) = agent.call("GET", &format!("/sessions/{id}/uis"), Some(1), None).await;
    let shown = uis[0]["id"].as_i64().unwrap_or_else(|| panic!("{:?}", last_asked(&agent, id)));
    let answer = json!({ "result": { "text": "yes" } });
    let path = format!("/sessions/{id}/uis/{shown}/answer");
    let (code, answered) = agent.call("POST", &path, Some(1), Some(answer)).await;
    assert!(code.is_success(), "{answered}");
    agent.ended(id).await;
    assert_eq!(count(&agent, id).await, 0);
    noted(&agent, id).await;
    say(&agent, id, "say bye").await;
    let (_, asked) = last_asked(&agent, id);
    assert!(asked.contains(&format!("- brx-ui:{shown} (showy/form), answered: ")), "{asked}");
}

/// A subagent that still runs after the answer keeps the work open, so that a later answer can get its
/// report.
#[tokio::test]
async fn a_running_subagent_keeps_the_work_open() {
    let agent = agent().await;
    let id = session(&agent, "study fig", true).await;
    noted(&agent, id).await;
    // Started from outside the answer, as the fake model waits for those it starts, and before it, so
    // that it's there when the answer ends.
    let started = subagent(&agent, id, "hang").await;
    say(&agent, id, "do it").await;
    settled().await;
    assert!(agent.state.runs.is_running(started));
    assert_eq!(note(&agent, id).await, None);
    say(&agent, id, "say hello").await;
    assert_eq!(count(&agent, id).await, 0);
    assert!(last_asked(&agent, id).1.contains(&secret("fig")));

    // Once it's over, the work can be folded after the next answer.
    assert!(agent.state.runs.end_subagents(id).await);
    say(&agent, id, "say hello again").await;
    noted(&agent, id).await;
    say(&agent, id, "say bye").await;
    assert_eq!(count(&agent, id).await, 1);
    assert!(!last_asked(&agent, id).1.contains(&secret("fig")));
}

/// Subagents' work isn't folded, and a side job gets its parent's conversation as it's folded, and
/// can read all of it back.
#[tokio::test]
async fn side_jobs_see_the_folded_work() {
    let agent = agent().await;
    let id = session(&agent, "study fig", true).await;
    noted(&agent, id).await;
    let job = json!({
        "title": "job", "prompt": "study plum", "model": "fake-1", "with_conversation": true,
    });
    say(&agent, id, &format!("start {job}")).await;
    let (_, list) = agent.call("GET", "/sessions", Some(1), None).await;
    let job = list.as_array().unwrap().iter().find(|s| s["parent_id"] == id).unwrap();
    let job = job["id"].as_i64().unwrap();
    let (asked, text) = last_asked(&agent, job);
    assert!(text.contains("[Note 1") && !text.contains(&secret("fig")));
    assert!(text.contains(&secret("plum")));
    assert!(asked.tools.iter().any(|tool| tool.name == "work_read"));
    settled().await;
    assert!(purposes(&agent, job).await.is_empty());
    let input = json!({ "note": 1, "search": "THE FIG IS" });
    let found = folds::read::call(&agent.db, job, "read", input).await;
    assert!(json!(found).to_string().contains(&secret("fig")), "{found:?}");
}

#[test]
fn reads_the_answers() {
    for answer in ["MOVED_ON", " **moved_on**.\n"] {
        assert!(moved_on(answer), "{answer}");
    }
    for answer in ["GOES_ON", "", "MOVED_ON or GOES_ON", "Not MOVED_ON"] {
        assert!(!moved_on(answer), "{answer}");
    }
    assert_eq!(number("Number 12."), Some(12));
    assert_eq!(number("the first"), None);
    assert_eq!(threshold(Some(10_000)), 1_000);
    assert_eq!(threshold(Some(1_000_000)), 15_000);
    assert_eq!(threshold(None), 15_000);
    assert_eq!(lowest(Some(&[Effort::High, Effort::Medium])), Some(Effort::Medium));
    assert_eq!(lowest(Some(&[])), None);
}
