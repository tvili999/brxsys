use std::time::Duration;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use futures_util::StreamExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::*;

mod branch;

use crate::automations::tests::Agent;

/// A session of user 1's on the fake provider, that nothing was said in.
async fn session(agent: &Agent, title: &str) -> i64 {
    let body = json!({ "title": title, "provider": "fake", "model": "fake-1" });
    let (code, made) = agent.call("POST", "/sessions", Some(1), Some(body)).await;
    assert_eq!(code, StatusCode::CREATED, "{made}");
    made["id"].as_i64().unwrap()
}

async fn post(agent: &Agent, id: i64, what: &str, body: Option<Value>) -> (StatusCode, Value) {
    let method = if what == "draft" { "PUT" } else { "POST" };
    let path = format!("/sessions/{id}/voice/{what}");
    agent.call(method, &path, Some(1), body).await
}

async fn say(agent: &Agent, id: i64, text: &str) {
    let key = format!("{:?}", Instant::now());
    let body = json!({ "key": key, "text": text, "language": "en" });
    let (code, error) = post(agent, id, "heard", Some(body)).await;
    assert_eq!(code, StatusCode::NO_CONTENT, "{error}");
}

async fn end_turn(agent: &Agent, id: i64) {
    let (code, error) = post(agent, id, "turn", None).await;
    assert_eq!(code, StatusCode::NO_CONTENT, "{error}");
}

async fn stored(agent: &Agent, id: i64) -> Vec<Event> {
    load_after(&agent.db, id, 0).await.unwrap()
}

/// The events once no call runs.
async fn settled(agent: &Agent, id: i64) -> Vec<Event> {
    for _ in 0..1000 {
        if agent.state.runs.voices.of(id).running.lock().await.calls.is_empty() {
            return stored(agent, id).await;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the voice calls of session {id} didn't end");
}

/// Waits until both calls wrote something.
async fn writing(agent: &Agent, id: i64) {
    for _ in 0..1000 {
        let voice = agent.state.runs.voices.of(id);
        let running = voice.running.lock().await;
        if running.calls.len() == 2 && running.calls.iter().all(|call| !call.text.is_empty()) {
            return;
        }
        drop(running);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the voice calls of session {id} wrote nothing");
}

fn kinds(events: &[Event]) -> Vec<&str> {
    events.iter().map(|event| event.kind.as_str()).collect()
}

/// The text of the last call for `purpose` that finished.
fn finished(events: &[Event], purpose: Purpose) -> &str {
    events
        .iter()
        .rfind(|event| event.kind == "call_finished" && event.is_for(purpose))
        .map(Event::text)
        .unwrap_or_default()
}

/// What the last call for `purpose` was sent.
async fn request(agent: &Agent, id: i64, purpose: Purpose) -> MessagesRequest {
    let purpose = json!(purpose);
    let json: String = sqlx::query_scalar(
        "SELECT request FROM voice_events WHERE session_id = ? AND kind = 'call_started'
         AND json_extract(data, '$.purpose') = ? ORDER BY id DESC LIMIT 1",
    )
    .bind(id)
    .bind(purpose.as_str())
    .fetch_one(&agent.db)
    .await
    .unwrap();
    serde_json::from_str(&json).unwrap()
}

async fn draft(agent: &Agent, id: i64) -> String {
    Conversation::load(&agent.db, id).await.unwrap().draft
}

fn choice() -> Option<Value> {
    Some(json!({ "provider": "fake", "model": "fake-1" }))
}

/// Each turn is answered and drafted, by calls that know the conversation and the session; the
/// draft is sent as the user's message, and the session's model sees nothing else of it.
#[tokio::test]
async fn talks_drafts_and_sends() {
    let agent = Agent::new().await;
    let id = session(&agent, NEW_TITLE).await;
    say(&agent, id, "say import my notes").await;
    end_turn(&agent, id).await;
    let events = settled(&agent, id).await;
    assert_eq!(kinds(&events)[..3], ["heard", "turn_ended", "call_started"]);
    assert_eq!(finished(&events, Purpose::Reply), "import my notes");
    assert_eq!(finished(&events, Purpose::Draft), "Do: say import my notes");
    let first = events.iter().filter(|event| event.kind == "first_text");
    assert_eq!(first.count(), 2);

    // Nothing new was said: asking again starts nothing.
    end_turn(&agent, id).await;
    assert_eq!(settled(&agent, id).await.len(), events.len());

    say(&agent, id, "skip the ones").await;
    say(&agent, id, "say that exist").await;
    end_turn(&agent, id).await;
    settled(&agent, id).await;
    let reply = request(&agent, id, Purpose::Reply).await;
    let said: Vec<_> = reply.messages.iter().map(|m| (m.role, m.text())).collect();
    assert_eq!(
        said,
        [
            (Role::User, "say import my notes".to_owned()),
            (Role::Assistant, "import my notes".to_owned()),
            (Role::User, "skip the ones say that exist".to_owned()),
        ]
    );
    let system = reply.system.unwrap();
    assert!(system.contains("Title: Voice session"), "{system}");
    assert!(system.contains("It's idle"), "{system}");
    assert!(system.contains("set to English"), "{system}");
    assert!(system.contains("Do: say import my notes"), "the draft: {system}");
    let drafting = request(&agent, id, Purpose::Draft).await.messages[0].text();
    assert!(drafting.contains("words): import my notes\nUser: skip the ones"), "{drafting}");
    assert!(!drafting.contains("Do: "), "from the conversation, not the last rewrite: {drafting}");
    assert!(drafting.ends_with(" Write it in English."), "{drafting}");

    let text = draft(&agent, id).await;
    let (code, sent) = post(&agent, id, "send", choice()).await;
    assert_eq!((code, &sent["sent"]), (StatusCode::OK, &json!(true)), "{sent}");
    let (code, _) = post(&agent, id, "send", choice()).await;
    assert_eq!(code, StatusCode::CONFLICT, "it was sent");
    agent.ended(id).await;
    let messages = agent.messages(id).await;
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0]["content"], json!([{ "type": "text", "text": text }]));
    assert_eq!(sessions::title_of(&agent.db, User(1), id).await.unwrap(), text);

    // The next draft starts over, knowing what was sent.
    assert_eq!(draft(&agent, id).await, "");
    say(&agent, id, "say more").await;
    end_turn(&agent, id).await;
    let events = settled(&agent, id).await;
    assert_eq!(finished(&events, Purpose::Draft), "Do: say more");
    let system = request(&agent, id, Purpose::Draft).await.system.unwrap();
    assert!(system.contains(&format!("User: {text}\n\nSession: ")), "{system}");
}

/// Speaking again cancels the calls, and the next ones read all that was said.
#[tokio::test]
async fn new_speech_cancels_and_loses_nothing() {
    let agent = Agent::new().await;
    let id = session(&agent, "voice").await;
    say(&agent, id, "hang").await;
    end_turn(&agent, id).await;
    writing(&agent, id).await;
    // Asked twice, they go on.
    end_turn(&agent, id).await;
    assert_eq!(agent.state.runs.voices.of(id).running.lock().await.calls.len(), 2);

    let (code, _) = post(&agent, id, "cancel", None).await;
    assert_eq!(code, StatusCode::NO_CONTENT);
    let events = stored(&agent, id).await;
    let cancelled: Vec<_> = events.iter().filter(|e| e.kind == "call_cancelled").collect();
    assert_eq!(cancelled.len(), 2);
    assert_eq!(cancelled[1].text(), "half a draft", "what it had is kept");
    assert_eq!(draft(&agent, id).await, "", "but isn't the draft");

    // Nothing came of the speech that cancelled them: the turn is still to be answered.
    end_turn(&agent, id).await;
    writing(&agent, id).await;
    // A phrase cancels them by itself.
    say(&agent, id, "say it").await;
    end_turn(&agent, id).await;
    let events = settled(&agent, id).await;
    assert_eq!(finished(&events, Purpose::Draft), "Do: hang, say it");
    assert!(!kinds(&events).contains(&"call_failed"));
}

/// A phrase sent again after a lost answer is kept once, and cancels nothing.
#[tokio::test]
async fn keeps_a_phrase_once() {
    let agent = Agent::new().await;
    let id = session(&agent, "voice").await;
    let body = json!({ "key": "k1", "text": " hang ", "language": "hu" });
    assert_eq!(post(&agent, id, "heard", Some(body.clone())).await.0, StatusCode::NO_CONTENT);
    end_turn(&agent, id).await;
    writing(&agent, id).await;
    assert_eq!(post(&agent, id, "heard", Some(body.clone())).await.0, StatusCode::NO_CONTENT);
    assert_eq!(agent.state.runs.voices.of(id).running.lock().await.calls.len(), 2);
    let events = stored(&agent, id).await;
    let heard: Vec<_> = events.iter().filter(|e| e.kind == "heard").map(Event::text).collect();
    assert_eq!(heard, ["hang"]);

    // The same key in another session is another phrase.
    let other = session(&agent, "other").await;
    assert_eq!(post(&agent, other, "heard", Some(body)).await.0, StatusCode::NO_CONTENT);
    assert_eq!(stored(&agent, other).await.len(), 1);
}

/// A recognizer that knows several languages may not tell which it heard: then the calls aren't told
/// one either.
#[tokio::test]
async fn takes_a_phrase_of_no_known_language() {
    let agent = Agent::new().await;
    let id = session(&agent, "voice").await;
    let body = json!({ "key": "k", "text": "say it" });
    assert_eq!(post(&agent, id, "heard", Some(body)).await.0, StatusCode::NO_CONTENT);
    end_turn(&agent, id).await;
    let events = settled(&agent, id).await;
    assert!(events[0].data.0.get("language").is_none());
    let system = request(&agent, id, Purpose::Draft).await.system.unwrap();
    assert!(!system.contains("The speech recognition is set to"), "{system}");
}

/// A failed rewrite keeps the last draft, and is tried again alone.
#[tokio::test]
async fn a_failed_call_keeps_the_draft() {
    let agent = Agent::new().await;
    let id = session(&agent, "voice").await;
    say(&agent, id, "say one").await;
    end_turn(&agent, id).await;
    settled(&agent, id).await;
    say(&agent, id, "fail").await;
    end_turn(&agent, id).await;
    let events = settled(&agent, id).await;
    let errors: Vec<_> = events
        .iter()
        .filter(|event| event.kind == "call_failed")
        .map(|event| event.data.0["error"].as_str().unwrap())
        .collect();
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(errors.contains(&"no draft today") && errors.contains(&"the model is overloaded"));
    assert_eq!(draft(&agent, id).await, "Do: say one");

    // What was said and isn't in the draft that's sent goes on to the next.
    let (code, sent) = post(&agent, id, "send", choice()).await;
    assert_eq!(code, StatusCode::OK, "{sent}");
    say(&agent, id, "say two").await;
    end_turn(&agent, id).await;
    let events = settled(&agent, id).await;
    assert_eq!(finished(&events, Purpose::Draft), "Do: fail, say two");
}

/// The user's edit is the draft: the next rewrite starts from it, and one that ran or that the user
/// hadn't seen is made anew.
#[tokio::test]
async fn an_edit_is_kept() {
    let agent = Agent::new().await;
    let id = session(&agent, "voice").await;
    say(&agent, id, "say one").await;
    end_turn(&agent, id).await;
    let events = settled(&agent, id).await;
    let base = events
        .iter()
        .rfind(|event| event.kind == "call_finished" && event.is_for(Purpose::Draft))
        .unwrap()
        .id;
    let edited = json!({ "text": "One, by hand", "base": base });
    assert_eq!(post(&agent, id, "draft", Some(edited)).await.0, StatusCode::NO_CONTENT);
    assert_eq!(draft(&agent, id).await, "One, by hand");
    end_turn(&agent, id).await;
    assert_eq!(kinds(&settled(&agent, id).await).last(), Some(&"edited"), "it has all that was said");

    say(&agent, id, "say two").await;
    end_turn(&agent, id).await;
    settled(&agent, id).await;
    let drafting = request(&agent, id, Purpose::Draft).await.messages[0].text();
    assert!(drafting.contains("then read:]\nOne, by hand\n[End of the edited draft]\nUser: say two"), "{drafting}");

    // An edit of the draft from before the last rewrite: what that had is to be drafted again, and
    // only that, as it was answered.
    let stale = json!({ "text": "One, again", "base": base });
    assert_eq!(post(&agent, id, "draft", Some(stale)).await.0, StatusCode::NO_CONTENT);
    let before = stored(&agent, id).await.len();
    end_turn(&agent, id).await;
    let events = settled(&agent, id).await;
    assert_eq!(
        kinds(&events[before..]),
        ["turn_ended", "call_started", "first_text", "call_finished"]
    );
    assert!(events.last().unwrap().is_for(Purpose::Draft));

    // One that runs is cancelled by an edit.
    say(&agent, id, "hang").await;
    end_turn(&agent, id).await;
    writing(&agent, id).await;
    let edited = json!({ "text": "Mine", "base": events.last().unwrap().id });
    assert_eq!(post(&agent, id, "draft", Some(edited)).await.0, StatusCode::NO_CONTENT);
    let voice = agent.state.runs.voices.of(id);
    let running: Vec<_> = voice.running.lock().await.calls.iter().map(|call| call.purpose).collect();
    assert_eq!(running, [Purpose::Reply]);
    assert_eq!(draft(&agent, id).await, "Mine");
}

/// While a run goes on, the draft waits in the session's queue, and the voice model knows what the
/// session does.
#[tokio::test]
async fn queues_the_draft_during_a_run() {
    let agent = Agent::new().await;
    let id = session(&agent, "busy").await;
    assert_eq!(agent.send(id, "hang").await, StatusCode::ACCEPTED);
    for _ in 0..500 {
        if agent.state.runs.doing(id).is_some_and(|doing| !doing.reply.is_empty()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    say(&agent, id, "say next").await;
    end_turn(&agent, id).await;
    settled(&agent, id).await;
    let system = request(&agent, id, Purpose::Reply).await.system.unwrap();
    assert!(system.contains("It's working on"), "{system}");
    assert!(system.contains("it's writing: thinking it over"), "{system}");
    let (code, sent) = post(&agent, id, "send", choice()).await;
    assert_eq!((code, &sent["sent"]), (StatusCode::OK, &json!(false)), "{sent}");
    assert_eq!(sent["item"]["text"], "Do: say next");
    let title = sessions::title_of(&agent.db, User(1), id).await.unwrap();
    assert_eq!(title, "busy", "only a voice session is named");
}

/// Reads the page's stream up to an event for which `until` holds.
async fn follow(agent: &Agent, id: i64, query: &str, until: &str) -> String {
    let request = Request::get(format!("/api/sessions/{id}/voice/events{query}"))
        .header("x-brxsys-user", "1")
        .body(Body::empty())
        .unwrap();
    let response = agent.router.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let mut body = response.into_body().into_data_stream();
    let mut read = String::new();
    let all = async {
        while !read.contains(until) {
            let Some(chunk) = body.next().await else { break };
            read.push_str(std::str::from_utf8(&chunk.unwrap()).unwrap());
        }
    };
    tokio::time::timeout(Duration::from_secs(10), all).await.unwrap();
    read
}

/// A page that comes gets what was stored and the calls' text so far, then what's new.
#[tokio::test]
async fn streams_the_events() {
    let agent = Agent::new().await;
    let id = session(&agent, "voice").await;
    say(&agent, id, "hang").await;
    end_turn(&agent, id).await;
    writing(&agent, id).await;
    let read = follow(&agent, id, "", "event: ready").await;
    assert!(read.contains(r#""kind":"heard""#), "{read}");
    assert!(read.contains(r#""text":"half a draft","whole":true"#), "{read}");
    assert!(!read.contains("You write the prompt"), "not what the calls were sent");
    let last = stored(&agent, id).await.last().unwrap().id;
    let read = follow(&agent, id, &format!("?after={last}"), "event: ready").await;
    assert!(!read.contains("event: event"), "{read}");

    let (live, ()) = tokio::join!(follow(&agent, id, "", r#""text":"say new""#), async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        say(&agent, id, "say new").await;
    });
    assert!(live.find("event: ready") < live.find("call_cancelled"), "{live}");

    // Deleting the session ends its streams, and deletes the conversation.
    let path = format!("/sessions/{id}");
    let (read, _) = tokio::join!(follow(&agent, id, "", "never"), async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        agent.call("DELETE", &path, Some(1), None).await
    });
    assert!(read.contains("event: ready"));
    assert!(stored(&agent, id).await.is_empty());
}

/// What comes for a session while it's deleted leaves no conversation of it in memory, whose
/// streams would never end.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn forgets_a_session_deleted_meanwhile() {
    let agent = Agent::new().await;
    for _ in 0..50 {
        let id = session(&agent, "gone").await;
        let asks: Vec<_> = (0..16)
            .map(|_| {
                let state = agent.state.clone();
                tokio::spawn(async move { voice_of(&state, User(1), id).await.is_ok() })
            })
            .collect();
        sessions::remove(&agent.state, User(1), id).await.unwrap();
        for ask in asks {
            ask.await.unwrap();
        }
        let active = agent.state.runs.voices.active.lock().unwrap();
        assert!(!active.contains_key(&id));
    }
}

/// A summary counts for what came before it, and long conversations are cut to their ends.
#[tokio::test]
async fn knows_the_session_within_limits() {
    let agent = Agent::new().await;
    let id = session(&agent, "long").await;
    let insert = async |role: &str, content: Value| {
        sqlx::query("INSERT INTO messages (session_id, role, content) VALUES (?, ?, ?)")
            .bind(id)
            .bind(role)
            .bind(content.to_string())
            .execute(&agent.db)
            .await
            .unwrap();
    };
    insert("user", json!([{ "type": "text", "text": "before it" }])).await;
    let summary = json!([{ "type": "text", "text": "the summary", "compaction": true }]);
    insert("user", summary).await;
    for n in 0..100 {
        let text = format!("reply {n} {}", "x".repeat(3000));
        insert("assistant", json!([{ "type": "text", "text": text }])).await;
    }
    let text = describe(&agent.state, User(1), id).await.unwrap();
    assert!(text.contains("the summary") && !text.contains("before it"));
    assert!(text.contains("reply 99") && !text.contains("reply 50"));
    assert!(text.chars().count() < MAX_RECENT + MAX_LAST_MESSAGE + MAX_SUMMARY + 1000);
    assert!(text.contains(&"x".repeat(3000)), "the last is whole");
    assert_eq!(text.matches(&"x".repeat(MAX_RECENT_MESSAGE)).count(), 1, "the others are cut");
    // Its end is kept, also when the user wrote since.
    let long = format!("the start {} the points", "x".repeat(MAX_LAST_MESSAGE));
    insert("assistant", json!([{ "type": "text", "text": long }])).await;
    insert("user", json!([{ "type": "text", "text": "and then?" }])).await;
    let text = describe(&agent.state, User(1), id).await.unwrap();
    assert!(text.contains("the points\n\nUser: and then?") && !text.contains("the start"));

    // The draft has what was said before the end that fits.
    say(&agent, id, "say start").await;
    end_turn(&agent, id).await;
    settled(&agent, id).await;
    say(&agent, id, &"y".repeat(MAX_CONVERSATION)).await;
    let conversation = Conversation::load(&agent.db, id).await.unwrap();
    let drafting = conversation.draft_prompt("").messages[0].text();
    assert!(drafting.contains("now:\n\nDo: say start\n\n"), "the draft goes along");
    assert!(!drafting.contains("User: say start"));

    assert_eq!(end_from(["a", "b"].into_iter()), 0);
    let long = "x".repeat(MAX_CONVERSATION);
    assert_eq!(end_from([long.as_str(), "b"].into_iter()), 1);
    assert_eq!(end_from(["a", long.as_str()].into_iter()), 1);
    assert_eq!((clip_start("árvíz", 2), clip_start("ab", 2)), ("…íz".into(), "ab".into()));
}

/// The settings' voice model answers, and calls a restart cut off are marked as failed.
#[tokio::test]
async fn uses_the_voice_model_and_marks_cut_off_calls() {
    let agent = Agent::new().await;
    let wanted = json!({ "voice_model": { "provider": "fake", "model": "fake-2" } });
    let (code, settings) = agent.call("PATCH", "/settings", Some(1), Some(wanted)).await;
    assert_eq!(code, StatusCode::OK, "{settings}");
    assert_eq!(settings["voice_model"]["model"], "fake-2");
    assert_eq!(settings["default_model"], Value::Null);
    let gone = json!({ "voice_model": { "provider": "fake", "model": "gone" } });
    let (code, _) = agent.call("PATCH", "/settings", Some(1), Some(gone)).await;
    assert_eq!(code, StatusCode::BAD_REQUEST);

    let id = session(&agent, "voice").await;
    say(&agent, id, "hang").await;
    end_turn(&agent, id).await;
    writing(&agent, id).await;
    assert_eq!(request(&agent, id, Purpose::Draft).await.model, "fake-2");
    mark_cut_off(&agent.db).await.unwrap();
    mark_cut_off(&agent.db).await.unwrap();
    let events = stored(&agent, id).await;
    let failed: Vec<_> = events.iter().filter(|e| e.kind == "call_failed").collect();
    assert_eq!(failed.len(), 2, "each once");
    assert!(failed[0].is_for(Purpose::Reply) && failed[1].is_for(Purpose::Draft));

    // Null goes back to the session's provider.
    let none = json!({ "voice_model": null });
    agent.call("PATCH", "/settings", Some(1), Some(none)).await;
    say(&agent, id, "say hi").await;
    end_turn(&agent, id).await;
    settled(&agent, id).await;
    assert_eq!(request(&agent, id, Purpose::Draft).await.model, "fake-1");
}

/// A temporary session whose voice conversation goes on isn't deleted for having no messages.
#[tokio::test]
async fn talking_keeps_a_temporary_session() {
    let agent = Agent::new().await;
    let (idle, talked) = (session(&agent, "idle").await, session(&agent, "talked").await);
    sqlx::query("UPDATE sessions SET updated_at = '2020-01-01T00:00:00.000Z'")
        .execute(&agent.db)
        .await
        .unwrap();
    say(&agent, talked, "hello").await;
    assert_eq!(sessions::remove_expired(&agent.state).await.unwrap(), 1);
    assert_eq!(stored(&agent, talked).await.len(), 1);
    assert!(sessions::ensure_owned(&agent.db, User(1), idle).await.is_err());
}

/// The debug view gets all that happened, also before the last draft was sent, how the phrases were
/// heard, and what a call was sent.
#[tokio::test]
async fn tells_what_happened_from_the_start() {
    let agent = Agent::new().await;
    let id = session(&agent, "voice").await;
    let timing = json!({
        "waited": 20, "speech_start": 2700, "speech_end": null, "took": 410, "left_out": 1,
        "interims": [{ "before": 1500, "text": "say" }, { "before": 300, "text": "say won" }],
    });
    let body = json!({ "key": "k", "text": "say one", "language": "en", "timing": timing });
    assert_eq!(post(&agent, id, "heard", Some(body)).await.0, StatusCode::NO_CONTENT);
    end_turn(&agent, id).await;
    settled(&agent, id).await;
    assert_eq!(post(&agent, id, "send", choice()).await.0, StatusCode::OK);
    say(&agent, id, "say two").await;

    let path = format!("/sessions/{id}/voice/history");
    let (code, history) = agent.call("GET", &path, Some(1), None).await;
    assert_eq!(code, StatusCode::OK, "{history}");
    let events = history.as_array().unwrap();
    assert_eq!(events.len(), stored(&agent, id).await.len());
    assert_eq!((&events[0]["kind"], &events[0]["timing"]), (&json!("heard"), &timing));
    assert_eq!(events.last().unwrap()["text"], "say two");
    assert!(events.last().unwrap().get("timing").is_none());
    let live = follow(&agent, id, "", "event: ready").await;
    assert_eq!(live.matches(r#""kind":"heard""#).count(), 1, "since the draft was sent: {live}");
    assert!(live.contains(r#"{"now":"2"#), "{live}");

    let started = events
        .iter()
        .find(|event| event["kind"] == "call_started" && event["purpose"] == "draft")
        .unwrap();
    let call = format!("/sessions/{id}/voice/calls/{}", started["id"]);
    let (code, sent) = agent.call("GET", &call, Some(1), None).await;
    assert_eq!(code, StatusCode::OK, "{sent}");
    assert_eq!(sent, json!(request(&agent, id, Purpose::Draft).await));
    assert!(sent["system"].as_str().unwrap().starts_with(DRAFT_PROMPT));

    // Not another session's or user's, and only a call was sent something.
    let other = session(&agent, "other").await;
    for (user, path) in [
        (2, path),
        (2, call),
        (1, format!("/sessions/{other}/voice/calls/{}", started["id"])),
        (1, format!("/sessions/{id}/voice/calls/{}", events[0]["id"])),
    ] {
        let (code, _) = agent.call("GET", &path, Some(user), None).await;
        assert_eq!(code, StatusCode::NOT_FOUND, "{path}");
    }
}

/// The panel gets what was said in pages, also from before a draft was sent.
#[tokio::test]
async fn pages_what_was_said() {
    let agent = Agent::new().await;
    let id = session(&agent, "voice").await;
    let timing = json!({ "waited": 20, "speech_start": null, "speech_end": null, "interims": [] });
    let body = json!({ "key": "k", "text": "say one", "language": "en", "timing": timing });
    assert_eq!(post(&agent, id, "heard", Some(body)).await.0, StatusCode::NO_CONTENT);
    end_turn(&agent, id).await;
    settled(&agent, id).await;
    assert_eq!(post(&agent, id, "send", choice()).await.0, StatusCode::OK);
    // Cut off once it said something, and before it did.
    say(&agent, id, "hang").await;
    end_turn(&agent, id).await;
    writing(&agent, id).await;
    say(&agent, id, "say two").await;
    let voice = agent.state.runs.voices.of(id);
    for text in ["", "half an answer"] {
        let data = json!({ "purpose": "reply", "text": text });
        let entry = Entry::of_call("call_cancelled", 1, data);
        voice.record(&agent.state.db, &mut *voice.running.lock().await, entry).await.unwrap();
    }

    let page = async |user, before: i64| {
        let path = format!("/sessions/{id}/voice/thread?before={before}");
        agent.call("GET", &path, Some(user), None).await
    };
    let all: Vec<Event> = stored(&agent, id)
        .await
        .into_iter()
        .filter(|event| match event.kind.as_str() {
            "heard" | "sent" => true,
            "call_finished" | "call_cancelled" => event.is_for(Purpose::Reply) && !event.text().is_empty(),
            _ => false,
        })
        .collect();
    let (mut read, mut before) = (Vec::new(), i64::MAX);
    loop {
        let (code, page) = page(1, before).await;
        assert_eq!(code, StatusCode::OK, "{page}");
        let events = page["events"].as_array().unwrap().clone();
        assert!(events.len() <= THREAD_PAGE && events.iter().all(|event| event.get("timing").is_none()));
        before = events[0]["id"].as_i64().unwrap();
        read.splice(0..0, events);
        if page["has_more"] == false {
            break;
        }
    }
    let ids = |events: &[Event]| events.iter().map(|event| json!(event.id)).collect::<Vec<_>>();
    assert_eq!(read.iter().map(|event| event["id"].clone()).collect::<Vec<_>>(), ids(&all));
    assert_eq!(read[0]["text"], "say one");
    assert_eq!(read.last().unwrap()["text"], "half an answer");
    assert!(read.len() > THREAD_PAGE);
    assert_eq!(page(1, before).await.1, json!({ "events": [], "has_more": false }));
    assert_eq!(page(2, before).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn refuses_others_and_bad_calls() {
    let agent = Agent::new().await;
    let id = session(&agent, "voice").await;
    let phrase = json!({ "key": "k", "text": "hi", "language": "en" });
    for (method, what, body) in [
        ("GET", "events", None),
        ("POST", "heard", Some(phrase)),
        ("POST", "cancel", None),
        ("POST", "turn", None),
        ("POST", "actions/1/cancel", Some(json!({ "by": "user" }))),
        ("POST", "calls/1/for-me", Some(json!({ "key": "k" }))),
        ("PUT", "draft", Some(json!({ "text": "x" }))),
        ("POST", "send", choice()),
    ] {
        let path = format!("/sessions/{id}/voice/{what}");
        let (code, _) = agent.call(method, &path, Some(2), body).await;
        assert_eq!(code, StatusCode::NOT_FOUND, "{what}");
    }
    for bad in [
        json!({ "key": "k", "text": " ", "language": "en" }),
        json!({ "key": "", "text": "hi", "language": "en" }),
        json!({ "key": "k", "text": "hi", "language": "de" }),
        json!({ "key": "k", "text": "x".repeat(100_001), "language": "en" }),
        json!({ "key": "k", "text": "hi", "language": "en", "timing": {
            "waited": 0, "interims": vec![json!({ "before": 0, "text": "h" }); MAX_INTERIMS + 1],
        } }),
        json!({ "key": "k", "text": "hi", "language": "en", "timing": {
            "waited": 0, "interims": [{ "before": 0, "text": "x".repeat(100_001) }],
        } }),
    ] {
        assert_eq!(post(&agent, id, "heard", Some(bad)).await.0, StatusCode::BAD_REQUEST);
    }
    let long = json!({ "text": "x".repeat(100_001) });
    assert_eq!(post(&agent, id, "draft", Some(long)).await.0, StatusCode::BAD_REQUEST);
    end_turn(&agent, id).await;
    assert!(stored(&agent, id).await.is_empty(), "nothing was said");

    // What each user chose.
    let get = async |user| agent.call("GET", "/voice/preferences", Some(user), None).await.1;
    let browser = json!({ "hu": null, "en": null });
    assert_eq!(
        get(1).await,
        json!({
            "language": null, "audio_notice_seen": false, "speak": false, "voices": browser,
            "talk_with": "model", "session_effort": "low", "own_voice": false,
        })
    );
    for change in [
        json!({ "audio_notice_seen": true }),
        json!({ "language": "hu" }),
        json!({ "speak": true }),
    ] {
        let (code, _) = agent.call("PATCH", "/voice/preferences", Some(1), Some(change)).await;
        assert_eq!(code, StatusCode::OK);
    }
    assert_eq!(
        get(1).await,
        json!({
            "language": "hu", "audio_notice_seen": true, "speak": true, "voices": browser,
            "talk_with": "model", "session_effort": "low", "own_voice": false,
        })
    );
    assert_eq!(get(2).await["language"], Value::Null);
    let bad = json!({ "language": "xx" });
    let (code, _) = agent.call("PATCH", "/voice/preferences", Some(1), Some(bad)).await;
    assert_eq!(code, StatusCode::BAD_REQUEST);
}

/// The events once no action goes on and no call runs.
async fn acted(agent: &Agent, id: i64) -> Vec<Event> {
    for _ in 0..1000 {
        let voice = agent.state.runs.voices.of(id);
        let running = voice.running.lock().await;
        if running.calls.is_empty() && running.action.is_none() {
            drop(running);
            return stored(agent, id).await;
        }
        drop(running);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the action of session {id} didn't end");
}

/// Waits until the draft is counted down; the action's id.
async fn counting(agent: &Agent, id: i64) -> i64 {
    for _ in 0..1000 {
        if let Some(last) = stored(agent, id).await.last()
            && last.kind == "action_counting"
        {
            return last.data.0["action"].as_i64().unwrap();
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("nothing is counted down in session {id}");
}

/// The last event's kind and data.
fn end(events: &[Event]) -> (&str, &Value) {
    let last = events.last().unwrap();
    (&last.kind, &last.data.0)
}

/// A page that follows the conversation: without one nothing is sent by itself.
fn watch(agent: &Agent, id: i64) -> broadcast::Receiver<Live> {
    agent.state.runs.voices.of(id).live.subscribe()
}

/// Told to, the model sends the draft: with what was said in the same breath, after a countdown,
/// once, with the model of the page.
#[tokio::test]
async fn sends_when_told() {
    let agent = Agent::new().await;
    let id = session(&agent, NEW_TITLE).await;
    let _pages = (watch(&agent, id), watch(&agent, id));
    say(&agent, id, "say one").await;
    end_turn(&agent, id).await;
    settled(&agent, id).await;
    say(&agent, id, "slowly tag it, then send it").await;
    let model = json!({ "provider": "fake", "model": "fake-2", "effort": null });
    assert_eq!(post(&agent, id, "turn", Some(model)).await.0, StatusCode::NO_CONTENT);
    // From two tabs.
    end_turn(&agent, id).await;
    let events = acted(&agent, id).await;
    let kinds = kinds(&events);
    let at = |kind| kinds.iter().rposition(|found| *found == kind).unwrap();
    assert_eq!(kinds.iter().filter(|kind| **kind == "action_started").count(), 1);
    assert!(at("action_started") < at("call_finished"), "the draft took longer: {kinds:?}");
    assert_eq!(kinds[at("call_finished")..], ["call_finished", "action_counting", "sent"]);
    let (_, sent) = end(&events);
    assert_eq!(sent["text"], "Do: say one, slowly tag it, then send it");
    assert_eq!(sent["action"], events[at("action_started")].id);

    agent.ended(id).await;
    tokio::time::sleep(COUNTDOWN).await;
    let messages = agent.messages(id).await;
    assert_eq!(messages.iter().filter(|message| message["role"] == "user").count(), 1);
    let model = sessions::model_of(&agent.db, User(1), id).await.unwrap().model;
    assert_eq!(model.as_deref(), Some("fake-2"));
    assert_eq!(draft(&agent, id).await, "");
}

/// Cancel, talking on, editing the draft and leaving the page each stop it, and the draft stays.
#[tokio::test]
async fn sending_can_be_stopped() {
    let agent = Agent::new().await;
    for by in ["user", "speech", "phrase", "edit", "typing", "left", "gone"] {
        let id = session(&agent, by).await;
        let page = watch(&agent, id);
        say(&agent, id, "say one, then send it").await;
        end_turn(&agent, id).await;
        let action = counting(&agent, id).await;
        let cancel = format!("actions/{action}/cancel");
        let wrong = format!("actions/{}/cancel", action + 1);
        let wanted = match by {
            "user" | "left" => {
                let body = Some(json!({ "by": by }));
                assert_eq!(post(&agent, id, &wrong, body.clone()).await.0, StatusCode::NO_CONTENT);
                assert_eq!(kinds(&stored(&agent, id).await).last(), Some(&"action_counting"));
                assert_eq!(post(&agent, id, &cancel, body).await.0, StatusCode::NO_CONTENT);
                by
            }
            "speech" => {
                post(&agent, id, "cancel", None).await;
                by
            }
            "typing" => {
                post(&agent, id, "cancel", Some(json!({ "by": "edit" }))).await;
                "edit"
            }
            "phrase" => {
                say(&agent, id, "say wait").await;
                "speech"
            }
            "edit" => {
                post(&agent, id, "draft", Some(json!({ "text": "Mine", "base": null }))).await;
                by
            }
            _ => {
                drop(page);
                "left"
            }
        };
        let events = acted(&agent, id).await;
        let cancelled = events.iter().find(|event| event.kind == "action_cancelled").unwrap();
        assert_eq!(cancelled.data.0, json!({ "action": action, "by": wanted }));
        tokio::time::sleep(COUNTDOWN * 2).await;
        assert!(!kinds(&stored(&agent, id).await).contains(&"sent"), "{by}");
        assert!(agent.messages(id).await.is_empty(), "{by}");
        let kept = if by == "edit" { "Mine" } else { "Do: say one, then send it" };
        assert_eq!(draft(&agent, id).await, kept);
    }
}

/// The model knows that what it asked for came to nothing.
#[tokio::test]
async fn the_model_learns_that_it_was_stopped() {
    let agent = Agent::new().await;
    let id = session(&agent, "voice").await;
    let _page = watch(&agent, id);
    say(&agent, id, "send it").await;
    end_turn(&agent, id).await;
    counting(&agent, id).await;
    say(&agent, id, "say wait").await;
    end_turn(&agent, id).await;
    settled(&agent, id).await;
    let reply = request(&agent, id, Purpose::Reply).await;
    assert_eq!(reply.tools.len(), 1);
    let [_, asked, answered] = &reply.messages[..] else {
        panic!("{:?}", reply.messages);
    };
    let [ContentBlock::ToolUse { id: call, .. }] = &asked.content[..] else {
        panic!("{asked:?}");
    };
    let [ContentBlock::ToolResult { tool_use_id, content, .. }, ContentBlock::Text { text }] =
        &answered.content[..]
    else {
        panic!("{answered:?}");
    };
    assert_eq!((call, text.as_str()), (tool_use_id, "say wait"));
    assert!(matches!(&content[0], ContentBlock::Text { text } if text.contains("stopped it")));
    let drafting = request(&agent, id, Purpose::Draft).await;
    assert!(drafting.tools.is_empty());
    assert!(!drafting.messages[0].text().contains("Assistant"), "it said nothing");

    // Cut off before the call, its result goes too.
    say(&agent, id, &"y".repeat(MAX_CONVERSATION)).await;
    let conversation = Conversation::load(&agent.db, id).await.unwrap();
    let messages = conversation.reply_prompt("", &[]).messages;
    assert_eq!((messages.len(), messages[0].content.len()), (1, 1));
}

/// Without a draft that has all that was said, nothing is sent.
#[tokio::test]
async fn sends_nothing_without_the_draft() {
    let agent = Agent::new().await;
    for (phrase, error) in [
        ("fail, then send it", "what you said last couldn't be written into the draft"),
        ("nothing, send it", "there's no draft to send"),
    ] {
        let id = session(&agent, "voice").await;
        let _page = watch(&agent, id);
        say(&agent, id, phrase).await;
        end_turn(&agent, id).await;
        let events = acted(&agent, id).await;
        let failed = events.iter().find(|event| event.kind == "action_failed").unwrap();
        assert_eq!(failed.data.0["error"], error);
        assert_eq!(draft(&agent, id).await, "");
        assert!(agent.messages(id).await.is_empty());
    }

    // Edited after it was said, but before the model answered.
    let id = session(&agent, "voice").await;
    let _page = watch(&agent, id);
    say(&agent, id, "send it").await;
    post(&agent, id, "draft", Some(json!({ "text": "Mine", "base": null }))).await;
    end_turn(&agent, id).await;
    let events = acted(&agent, id).await;
    let stopped = events.iter().find(|event| event.kind == "action_cancelled").unwrap();
    assert_eq!(stopped.data.0["by"], "edit");
    assert!(!kinds(&events).contains(&"action_counting"));
}

/// The Send button during the countdown sends once, and an action a restart cut off is over.
#[tokio::test]
async fn an_action_ends_once() {
    let agent = Agent::new().await;
    let id = session(&agent, "voice").await;
    let _page = watch(&agent, id);
    say(&agent, id, "send it").await;
    end_turn(&agent, id).await;
    let action = counting(&agent, id).await;
    assert_eq!(post(&agent, id, "send", choice()).await.0, StatusCode::OK);
    tokio::time::sleep(COUNTDOWN * 2).await;
    let events = stored(&agent, id).await;
    assert_eq!((end(&events).0, &end(&events).1["action"]), ("sent", &json!(action)));
    assert_eq!(kinds(&events).iter().filter(|kind| **kind == "sent").count(), 1);
    mark_cut_off(&agent.db).await.unwrap();
    assert_eq!(stored(&agent, id).await.len(), events.len());

    say(&agent, id, "send it").await;
    end_turn(&agent, id).await;
    let action = counting(&agent, id).await;
    mark_cut_off(&agent.db).await.unwrap();
    let events = stored(&agent, id).await;
    assert_eq!(end(&events), ("action_cancelled", &json!({ "action": action, "by": "restart" })));
}

/// Reading an answer aloud, and what cut it off, are events, kept once each.
#[tokio::test]
async fn keeps_what_was_spoken() {
    let agent = Agent::new().await;
    let id = session(&agent, "voice").await;
    let start = |call: i64| json!({
        "key": "s1", "call": call, "language": "hu", "waited": 5,
        "voice": { "provider": "speaks", "voice": "anna" },
    });
    let code = async |what: &str, body: Value| post(&agent, id, what, Some(body)).await.0;
    say(&agent, id, "say hello").await;
    let heard = stored(&agent, id).await[0].id;
    assert_eq!(code("speaking", start(heard)).await, StatusCode::NOT_FOUND, "not a call");
    end_turn(&agent, id).await;
    let events = settled(&agent, id).await;
    let call = events.iter().find(|event| event.kind == "call_started").unwrap().id;
    let drafted = draft(&agent, id).await;

    let end = json!({ "text": "Hello.", "by": "speech", "waited": 0 });
    assert_eq!(code("speaking/s1/end", end.clone()).await, StatusCode::NOT_FOUND);
    for _ in 0..2 {
        assert_eq!(code("speaking", start(call)).await, StatusCode::NO_CONTENT);
    }
    let pause = |number: u32| json!({ "number": number, "ms": 1200, "heard": "ahem", "waited": 0 });
    for number in [1, 1, 2] {
        assert_eq!(code("speaking/s1/pauses", pause(number)).await, StatusCode::NO_CONTENT);
    }
    assert_eq!(code("speaking/s0/pauses", pause(1)).await, StatusCode::NOT_FOUND);
    for _ in 0..2 {
        assert_eq!(code("speaking/s1/end", end.clone()).await, StatusCode::NO_CONTENT);
    }
    let bad = json!({ "text": "", "by": "boredom", "waited": 0 });
    assert!(code("speaking/s1/end", bad).await.is_client_error());

    let spoken = stored(&agent, id).await.split_off(events.len());
    let paused = "speaking_paused";
    assert_eq!(kinds(&spoken), ["speaking_started", paused, paused, "speaking_ended"]);
    let (started, ended) = (spoken[0].json(), spoken[3].json());
    let pause = spoken[2].json();
    assert_eq!((&pause["speaking"], &pause["number"]), (&json!(spoken[0].id), &json!(2)));
    assert_eq!((&pause["heard"], &pause["by"]), (&json!("ahem"), &Value::Null));
    assert_eq!((&started["call"], &started["voice"]["voice"]), (&json!(call), &json!("anna")));
    assert_eq!((&ended["speaking"], &ended["by"]), (&json!(spoken[0].id), &json!("speech")));
    // No key of another one gets in the way of an end.
    for key in ["s2 ended", "s2"] {
        let mut start = start(call);
        start["key"] = json!(key);
        assert_eq!(code("speaking", start).await, StatusCode::NO_CONTENT);
    }
    assert_eq!(code("speaking/s2/end", end).await, StatusCode::NO_CONTENT);
    assert_eq!(kinds(&stored(&agent, id).await).last(), Some(&"speaking_ended"));
    // It changes nothing of the conversation.
    end_turn(&agent, id).await;
    assert_eq!(settled(&agent, id).await.len(), events.len() + 7);
    assert_eq!(draft(&agent, id).await, drafted);

    let path = format!("/sessions/{id}/voice/speaking");
    let (code, _) = agent.call("POST", &path, Some(2), Some(start(call))).await;
    assert_eq!(code, StatusCode::NOT_FOUND, "another user's");
    let path = format!("/sessions/{id}/voice/speaking/s1/pauses");
    let body = json!({ "number": 3, "ms": 1, "heard": "", "waited": 0 });
    let (code, _) = agent.call("POST", &path, Some(2), Some(body)).await;
    assert_eq!(code, StatusCode::NOT_FOUND, "another user's");
}

/// Tells that the answer of the last reply call was read up to `text`, and what cut it off.
async fn read_aloud(agent: &Agent, id: i64, text: &str, by: &str) {
    let events = stored(agent, id).await;
    let started = |event: &&Event| event.kind == "call_started" && event.is_for(Purpose::Reply);
    let call = events.iter().rfind(started).unwrap().id;
    let key = format!("read {call}");
    let start = json!({ "key": key, "call": call, "language": "en", "voice": null, "waited": 0 });
    assert_eq!(post(agent, id, "speaking", Some(start)).await.0, StatusCode::NO_CONTENT);
    let end = json!({ "text": text, "by": by, "waited": 0 });
    let path = format!("speaking/{}/end", key.replace(' ', "%20"));
    assert_eq!(post(agent, id, &path, Some(end)).await.0, StatusCode::NO_CONTENT);
}

/// What the last call that answers was sent, one line for each message.
async fn told(agent: &Agent, id: i64) -> Vec<String> {
    let messages = request(agent, id, Purpose::Reply).await.messages;
    messages.iter().map(|message| message.text()).collect()
}

/// The agenda after an answer is split off, whatever pieces the answer comes in, and none of it is
/// ever shown.
#[tokio::test]
async fn splits_off_the_agenda() {
    let answer = "Good. a = b\n=\nNext, the originals?\n\n===\nnow: originals\nnext: index";
    let mut call = Call {
        id: 1,
        purpose: Purpose::Reply,
        doubted: Vec::new(),
        unasked: false,
        through: 1,
        in_branch: false,
        text: String::new(),
        task: tokio::spawn(async {}).abort_handle(),
    };
    let mut shown = String::new();
    for piece in answer.split_inclusive(|_| true) {
        call.text.push_str(piece);
        assert!(call.shown().starts_with(&shown), "{shown:?}, then {:?}", call.shown());
        shown = call.shown().to_owned();
        assert!(!shown.contains("==") && !shown.contains("now"), "{shown:?}");
    }
    assert_eq!(shown, "Good. a = b\n=\nNext, the originals?\n\n");

    assert_eq!(split_agenda("Hi.\n="), ("Hi.\n", None));
    assert_eq!(split_agenda("Hi."), ("Hi.", None));
    assert_eq!(split_agenda("===\nnow: a"), ("", Some("now: a")));
    assert_eq!(split_agenda("Hi.\r\n === \r\nnow: a"), ("Hi.\r\n", Some("now: a")));
    // A heading's underline isn't it.
    let heading = "Title\n=====\nBody\n";
    assert_eq!(split_agenda(heading), (heading, None));
    assert_eq!(split_agenda(&format!("{heading}===\nnow: a")), (heading, Some("now: a")));

    let topic = |state, text: &str| Some(Topic { state, text: text.into() });
    assert_eq!(Topic::parse("now: the images"), topic(TopicState::Now, "the images"));
    assert_eq!(Topic::parse("- Done: links: rewrite \r"), topic(TopicState::Done, "links: rewrite"));
    for unknown in ["", "===", "later: x", "next:", "now the images"] {
        assert_eq!(Topic::parse(unknown), None, "{unknown}");
    }
}

/// The agenda is kept with the answer and given back, but isn't in the answer, the stream or the
/// draft. An answer without one keeps the last.
#[tokio::test]
async fn keeps_the_agenda() {
    let agent = Agent::new().await;
    let id = session(&agent, "voice").await;
    let _page = watch(&agent, id);
    let mut live = watch(&agent, id);
    say(&agent, id, "say Hello.¶===¶now: images¶what else¶done: links, rewrite¶next: index").await;
    end_turn(&agent, id).await;
    let events = settled(&agent, id).await;
    assert_eq!(finished(&events, Purpose::Reply), "Hello.");
    let agenda = json!([
        { "state": "now", "text": "images" },
        { "state": "done", "text": "links, rewrite" },
        { "state": "next", "text": "index" },
    ]);
    let answered = |event: &&Event| event.kind == "call_finished" && event.is_for(Purpose::Reply);
    let reply = events.iter().find(answered).unwrap();
    assert_eq!(reply.data.0["agenda"], agenda);
    while let Ok(event) = live.try_recv() {
        if let Live::Text { call, text, .. } = event
            && Some(call) == reply.call_id
        {
            assert_eq!(text, "Hello.\n");
        }
    }
    let system = request(&agent, id, Purpose::Reply).await.system.unwrap();
    assert!(system.contains("left it\n\nNone yet: the conversation starts.\n\n#"), "{system}");
    assert!(system.ends_with("\n\nThe user speaks English. Answer in English."), "{system}");

    // Neither an answer without one nor one that was cancelled or failed changes it.
    for phrase in ["say Fine.", "hang", "fail"] {
        say(&agent, id, phrase).await;
        end_turn(&agent, id).await;
        if phrase == "hang" {
            writing(&agent, id).await;
        } else {
            settled(&agent, id).await;
        }
        let system = request(&agent, id, Purpose::Reply).await.system.unwrap();
        let lines = "left it\n\nnow: images\ndone: links, rewrite\nnext: index\n\n#";
        assert!(system.contains(lines), "{phrase}: {system}");
    }
    let drafting = request(&agent, id, Purpose::Draft).await;
    let text = drafting.messages[0].text();
    assert!(text.contains("words): Hello.\nUser: say Fine."), "{text}");
    assert!(!drafting.system.unwrap().contains("agenda"));
    post(&agent, id, "cancel", None).await;

    // Sent, what's still open goes on, for a page that comes later too.
    post(&agent, id, "draft", Some(json!({ "text": "Mine", "base": null }))).await;
    assert_eq!(post(&agent, id, "send", choice()).await.0, StatusCode::OK);
    let open = json!([{ "state": "now", "text": "images" }, { "state": "next", "text": "index" }]);
    let sent = stored(&agent, id).await.pop().unwrap();
    assert_eq!((sent.kind.as_str(), &sent.data.0["agenda"]), ("sent", &open));
    say(&agent, id, "say on").await;
    end_turn(&agent, id).await;
    settled(&agent, id).await;
    let system = request(&agent, id, Purpose::Reply).await.system.unwrap();
    assert!(system.contains("left it\n\nnow: images\nnext: index\n\n#"), "{system}");
}

/// The call that answers knows what was said before the draft was sent, and where that was; what the
/// draft didn't have yet comes after it. The call that drafts starts over.
#[tokio::test]
async fn remembers_what_was_said_before_sending() {
    let agent = Agent::new().await;
    let id = session(&agent, "voice").await;
    let _page = watch(&agent, id);
    say(&agent, id, "say one").await;
    end_turn(&agent, id).await;
    settled(&agent, id).await;
    say(&agent, id, "say two").await;
    assert_eq!(post(&agent, id, "send", choice()).await.0, StatusCode::OK);
    end_turn(&agent, id).await;
    settled(&agent, id).await;
    let after = format!("{SENT_MARK}\nsay two");
    assert_eq!(told(&agent, id).await, ["say one", "one", &after]);
    let drafting = request(&agent, id, Purpose::Draft).await.messages[0].text();
    assert!(drafting.contains("far:\n\nUser: say two\n\n"), "{drafting}");
    assert!(drafting.contains(NOTHING_YET) && !drafting.contains(NOTHING_NEW), "{drafting}");

    // Sent by the model: it's told that this worked.
    say(&agent, id, "send it").await;
    end_turn(&agent, id).await;
    assert_eq!(end(&acted(&agent, id).await).0, "sent");
    say(&agent, id, "say three").await;
    end_turn(&agent, id).await;
    settled(&agent, id).await;
    let messages = request(&agent, id, Purpose::Reply).await.messages;
    let texts: Vec<_> = messages.iter().map(|message| message.text()).collect();
    let last = format!("{SENT_MARK}\nsay three");
    assert_eq!(texts, ["say one", "one", &after, "two", "send it", "", &last]);
    let ContentBlock::ToolResult { content, .. } = &messages[6].content[0] else {
        panic!("{:?}", messages[6]);
    };
    assert!(matches!(&content[0], ContentBlock::Text { text } if text.starts_with("It was sent")));

    // Within the limit.
    say(&agent, id, &"y".repeat(MAX_CONVERSATION - 50)).await;
    end_turn(&agent, id).await;
    settled(&agent, id).await;
    assert_eq!(told(&agent, id).await.len(), 1);
}

/// The model is told where the user cut it off, also when it was still writing, and only then.
#[tokio::test]
async fn tells_where_it_was_cut_off() {
    let agent = Agent::new().await;
    let id = session(&agent, "voice").await;
    say(&agent, id, "say One two three four five six seven. And more.").await;
    end_turn(&agent, id).await;
    settled(&agent, id).await;
    read_aloud(&agent, id, "One two three four five six seven.", "speech").await;
    say(&agent, id, "say wait").await;
    end_turn(&agent, id).await;
    settled(&agent, id).await;
    let note = "[They cut you off after \"…two three four five six seven.\"]\nsay wait";
    assert_eq!(told(&agent, id).await[1..], ["One two three four five six seven. And more.", note]);
    let drafting = request(&agent, id, Purpose::Draft).await.messages[0].text();
    assert!(!drafting.contains("cut you off"), "{drafting}");

    read_aloud(&agent, id, "wait", "off").await;
    say(&agent, id, "hang").await;
    end_turn(&agent, id).await;
    writing(&agent, id).await;
    assert_eq!(told(&agent, id).await[4..], ["hang"], "they only turned it off");
    read_aloud(&agent, id, "thinking", "click").await;
    // Nothing came of it: it's to answer the same words again.
    post(&agent, id, "cancel", None).await;
    end_turn(&agent, id).await;
    writing(&agent, id).await;
    assert_eq!(told(&agent, id).await[4..], ["hang"]);
    say(&agent, id, "say yes").await;
    end_turn(&agent, id).await;
    settled(&agent, id).await;
    let note = "[They cut you off after \"…thinking\"]\nsay yes";
    assert_eq!(told(&agent, id).await[4..], ["hang", "thinking", note]);
    let drafting = request(&agent, id, Purpose::Draft).await.messages[0].text();
    assert!(drafting.contains("words): thinking\nUser: say yes"), "{drafting}");
}

/// Cut off before its first word was read, there's nothing to tell the model, and one that was still
/// being written then counts as not said.
#[tokio::test]
async fn tells_nothing_when_nothing_was_read() {
    let agent = Agent::new().await;
    let id = session(&agent, "voice").await;
    say(&agent, id, "say One two.").await;
    end_turn(&agent, id).await;
    settled(&agent, id).await;
    read_aloud(&agent, id, "", "click").await;
    say(&agent, id, "hang").await;
    end_turn(&agent, id).await;
    writing(&agent, id).await;
    assert_eq!(told(&agent, id).await[1..], ["One two.", "hang"]);
    read_aloud(&agent, id, " ", "speech").await;
    say(&agent, id, "say yes").await;
    end_turn(&agent, id).await;
    settled(&agent, id).await;
    assert_eq!(told(&agent, id).await[1..], ["One two.", "hang say yes"]);
    let drafting = request(&agent, id, Purpose::Draft).await.messages[0].text();
    assert!(drafting.contains("User: hang\nUser: say yes"), "{drafting}");
}

/// A rewrite that finds nothing to write leaves the draft there is.
#[tokio::test]
async fn an_empty_rewrite_keeps_the_draft() {
    let agent = Agent::new().await;
    let id = session(&agent, "voice").await;
    let _page = watch(&agent, id);
    say(&agent, id, "say one").await;
    end_turn(&agent, id).await;
    settled(&agent, id).await;
    say(&agent, id, "nothing, send it").await;
    end_turn(&agent, id).await;
    let events = acted(&agent, id).await;
    assert!(request(&agent, id, Purpose::Draft).await.messages[0].text().contains(NOTHING_NEW));
    assert_eq!(finished(&events, Purpose::Draft), "");
    let (kind, sent) = end(&events);
    assert_eq!((kind, &sent["text"]), ("sent", &json!("Do: say one")));
}

/// Told in what language to answer only at the end. When the recognizer didn't say which it was, the
/// words tell, or those before them.
#[tokio::test]
async fn names_the_language_last() {
    let agent = Agent::new().await;
    let id = session(&agent, "voice").await;
    let hungarian = "The user speaks Hungarian. Answer in Hungarian, and address the user informally (tegezve).";
    for (language, text, wanted) in [
        (None, "say ja, das ist gut", "Answer in the language the user spoke last."),
        (Some("hu"), "say hi", hungarian),
        (None, "say what is the plan", "Answer in English."),
        (None, "say hm", "Answer in English."),
        (None, "say és a képek?", hungarian),
    ] {
        let body = json!({ "key": text, "text": text, "language": language });
        assert_eq!(post(&agent, id, "heard", Some(body)).await.0, StatusCode::NO_CONTENT);
        end_turn(&agent, id).await;
        settled(&agent, id).await;
        let system = request(&agent, id, Purpose::Reply).await.system.unwrap();
        assert!(system.ends_with(wanted), "{text}: {system}");
        assert_eq!(system.contains("speech recognition is set to"), language.is_some());
    }
    assert!(!REPLY_PROMPT.contains("Hungarian"));

    assert_eq!(guess_language("Wait, is the wiki ready?"), Some("en"));
    assert_eq!(guess_language("Jó, küldd el."), Some("hu"));
    assert_eq!(guess_language("Bővebben?"), Some("hu"));
    assert_eq!(guess_language("Und was will er in der Datei?"), None);
}

async fn for_me(agent: &Agent, id: i64, call: i64, key: &str) -> StatusCode {
    post(agent, id, &format!("calls/{call}/for-me"), Some(json!({ "key": key }))).await.0
}

/// The answer that took what was said last as not for it.
fn not_for_me(events: &[Event]) -> &Event {
    events.iter().rfind(|event| !event.not_for_me().is_empty()).expect("nothing was left out")
}

/// Words to somebody else get no answer, and are in no draft and no later call; those said before stay.
#[tokio::test]
async fn words_to_others_are_left_out() {
    let agent = Agent::new().await;
    let id = session(&agent, "voice").await;
    say(&agent, id, "say one¶===¶now: one").await;
    end_turn(&agent, id).await;
    settled(&agent, id).await;
    let before = draft(&agent, id).await;

    say(&agent, id, "tea, honey?").await;
    end_turn(&agent, id).await;
    let events = settled(&agent, id).await;
    let left_out = not_for_me(&events);
    let phrase = events.iter().rfind(|event| event.kind == "heard").unwrap().id;
    assert_eq!((left_out.text(), left_out.not_for_me()), ("", vec![phrase]));
    assert_eq!(draft(&agent, id).await, before, "what the draft call wrote from them is dropped");
    let conversation = Conversation::load(&agent.db, id).await.unwrap();
    assert_eq!(conversation.agenda.len(), 1, "the agenda stays");
    let count = events.len();
    end_turn(&agent, id).await;
    assert_eq!(settled(&agent, id).await.len(), count, "nothing is left to answer");

    say(&agent, id, "say two").await;
    end_turn(&agent, id).await;
    settled(&agent, id).await;
    for purpose in [Purpose::Reply, Purpose::Draft] {
        let sent = request(&agent, id, purpose).await;
        assert!(!sent.messages.iter().any(|message| message.text().contains("honey")));
    }
    assert!(!draft(&agent, id).await.contains("honey"));

    // The thread's pages have what the line in it needs.
    let path = format!("/sessions/{id}/voice/thread?before={}", left_out.id + 1);
    let (_, page) = agent.call("GET", &path, Some(1), None).await;
    assert_eq!(page["events"].as_array().unwrap().last().unwrap()["not_for_me"], json!([phrase]));
}

/// The user says that they were for it: then they're answered and drafted, without a doubt.
#[tokio::test]
async fn words_that_were_for_it_after_all() {
    let agent = Agent::new().await;
    let id = session(&agent, "voice").await;
    say(&agent, id, "the honey").await;
    say(&agent, id, "import").await;
    end_turn(&agent, id).await;
    let events = settled(&agent, id).await;
    let call = not_for_me(&events).call_id.unwrap();
    assert_eq!(for_me(&agent, id, call, "f1").await, StatusCode::NO_CONTENT);
    assert_eq!(for_me(&agent, id, call, "f2").await, StatusCode::NO_CONTENT, "kept once");
    assert_eq!(for_me(&agent, id, call + 1, "f3").await, StatusCode::NOT_FOUND);
    end_turn(&agent, id).await;
    let events = settled(&agent, id).await;
    assert_eq!(kinds(&events).iter().filter(|kind| **kind == "for_me").count(), 1);
    assert_eq!(finished(&events, Purpose::Reply), "yes, dear");
    assert_eq!(draft(&agent, id).await, "Do: the honey import");
    let said = request(&agent, id, Purpose::Reply).await.messages;
    assert_eq!(said.len(), 1);
    assert_eq!(said[0].text(), "the honey import");

    // The next words may be for others again.
    say(&agent, id, "more honey?").await;
    end_turn(&agent, id).await;
    let events = settled(&agent, id).await;
    assert_eq!(not_for_me(&events).not_for_me().len(), 1);
    assert_eq!(draft(&agent, id).await, "Do: the honey import");
}

/// What was said before the words to somebody else, and wasn't answered as those cut it off, still is.
#[tokio::test]
async fn an_answer_cut_off_by_words_to_others_is_made_again() {
    let agent = Agent::new().await;
    let id = session(&agent, "voice").await;
    say(&agent, id, "hang").await;
    end_turn(&agent, id).await;
    writing(&agent, id).await;
    say(&agent, id, "not now, honey").await;
    end_turn(&agent, id).await;
    let events = settled(&agent, id).await;
    assert_eq!(not_for_me(&events).not_for_me().len(), 1, "only the last words are left out");
    end_turn(&agent, id).await;
    writing(&agent, id).await;
    assert_eq!(request(&agent, id, Purpose::Reply).await.messages[0].text(), "hang");
    let drafting = request(&agent, id, Purpose::Draft).await.messages[0].text();
    assert!(drafting.contains("User: hang") && !drafting.contains("honey"), "{drafting}");
}

/// The words for no answer are never shown, also not while they come.
#[test]
fn hides_that_it_isnt_for_it() {
    for (text, whole, expected) in [
        ("", false, true),
        ("[not", false, true),
        ("[not", true, false),
        (" [Not for me]", true, true),
        ("[not for me]\n===\nnow: x", true, true),
        ("[note]", false, false),
        ("Not for me to say.", false, false),
    ] {
        assert_eq!(is_not_for_me(text, whole), expected, "{text:?}");
    }
}

/// An answer that went on after it was cut off, as the words weren't for it, was read to its end.
#[test]
fn an_answer_that_went_on_isnt_cut_off() {
    let event = |id: i64, kind: &str, data: Value, call: Option<i64>| Event {
        id,
        kind: kind.into(),
        data: Data(data),
        call_id: call,
        created_at: String::new(),
    };
    let mut events = vec![
        event(5, "speaking_started", json!({}), Some(1)),
        event(6, "speaking_ended", json!({ "speaking": 5, "text": "One.", "by": "speech" }), None),
    ];
    let cuts = |events: &[Event]| cut_off(&events.iter().collect::<Vec<_>>()).get(&1).map(|cut| cut.to_string());
    assert_eq!(cuts(&events).as_deref(), Some("One."));
    events.push(event(7, "speaking_started", json!({}), Some(1)));
    events.push(event(8, "speaking_ended", json!({ "speaking": 7, "text": "One. Two." }), None));
    assert_eq!(cuts(&events), None);
}
