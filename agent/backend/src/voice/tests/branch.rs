//! Talking with a branch of the session.

mod news;

use super::*;
use crate::voice::{branch::effort, passing::split_message};

/// An agent whose user talks with the session itself.
async fn agent() -> Agent {
    let agent = Agent::new().await;
    prefer(&agent, json!({ "talk_with": "session" })).await;
    agent
}

async fn prefer(agent: &Agent, changes: Value) -> Value {
    let (code, now) = agent.call("PATCH", "/voice/preferences", Some(1), Some(changes)).await;
    assert_eq!(code, StatusCode::OK, "{now}");
    now
}

/// Says it, and waits for the answer: the event of the call's end.
async fn ask(agent: &Agent, id: i64, text: &str) -> Event {
    say(agent, id, text).await;
    end_turn(agent, id).await;
    reply(agent, id).await
}

async fn reply(agent: &Agent, id: i64) -> Event {
    let events = settled(agent, id).await;
    let ends = ["call_finished", "call_failed", "call_cancelled"];
    let is_end = |e: &&Event| ends.contains(&&*e.kind) && e.is_for(Purpose::Reply);
    events.iter().rfind(is_end).unwrap().clone()
}

/// What the provider was asked last, of the requests with these words, in a branch or not.
fn asked(agent: &Agent, words: &str, in_branch: bool) -> MessagesRequest {
    let asked = agent.asked.lock().unwrap();
    let is_it = |request: &&MessagesRequest| {
        name(request).contains("-voice-") == in_branch
            && request.messages.iter().any(|message| message.text().contains(words))
    };
    asked.iter().rfind(is_it).unwrap_or_else(|| panic!("nothing asked with {words}")).clone()
}

fn name(request: &MessagesRequest) -> &str {
    request.session.as_deref().unwrap_or_default()
}

/// The model gets the session as it is, then the voice conversation, and the session gets nothing of it.
#[tokio::test]
async fn answers_with_what_the_session_knows() {
    let agent = agent().await;
    std::fs::write(agent.shared().join("oak.md"), "The oak's code is 4711.").unwrap();
    let id = session(&agent, "oak").await;
    agent.send(id, "read oak.md").await;
    agent.ended(id).await;
    let own = asked(&agent, "read oak.md", false);

    let answer = ask(&agent, id, "say it's 4711").await;
    assert_eq!(answer.text(), "it's 4711");
    let first = asked(&agent, "say it's 4711", true);
    assert_eq!((&first.system, &first.tools), (&own.system, &own.tools));
    assert_eq!(first.model, own.model);
    assert_eq!(first.branch_of, own.session);
    assert!(first.messages.starts_with(&own.messages));
    assert!(json!(first.messages).to_string().contains("The oak's code is 4711."));
    let [.., last] = &first.messages[..] else { panic!() };
    assert_eq!(first.messages.len(), own.messages.len() + 2, "its last reply, and the user's words");
    let words = last.text();
    assert!(words.starts_with("[From here on this is a spoken conversation"), "{words}");
    assert!(words.contains("The session now: It's idle"), "{words}");
    assert!(words.ends_with("Answer in English.]\n\nsay it's 4711"), "{words}");
    assert!(!words.contains("What was said in the spoken conversation"), "{words}");

    // For the debug view: only what the branch added.
    let events = stored(&agent, id).await;
    let started = events.iter().find(|e| e.kind == "call_started" && e.is_for(Purpose::Reply));
    let data = &started.unwrap().data.0;
    assert_eq!((&data["branch"], &data["model"]), (&json!(true), &json!("fake-1")));
    let path = format!("/sessions/{id}/voice/calls/{}", started.unwrap().id);
    let (_, kept) = agent.call("GET", &path, Some(1), None).await;
    assert_eq!(kept["before"], json!(own.messages.len() + 1));
    assert_eq!(kept["messages"].as_array().unwrap().len(), 1);
    assert!(!events.iter().any(|event| event.is_for(Purpose::Draft)), "there's no draft");

    // The branch goes on.
    ask(&agent, id, "say the second").await;
    let second = asked(&agent, "say the second", true);
    assert_eq!(name(&second), name(&first));
    assert!(second.messages.starts_with(&first.messages));
    let said: Vec<_> = second.messages[first.messages.len()..].iter().map(|m| m.text()).collect();
    assert_eq!(said, ["it's 4711", "[The user speaks English. Answer in English.]\n\nsay the second"]);

    // The session goes on without it, and then there's a new branch, from there.
    agent.send(id, "say typed by the oak").await;
    agent.ended(id).await;
    let typed = json!(asked(&agent, "say typed by the oak", false).messages).to_string();
    assert!(!typed.contains("spoken") && !typed.contains("the second"), "{typed}");
    ask(&agent, id, "say the third").await;
    let third = asked(&agent, "say the third", true);
    assert_ne!(name(&third), name(&first));
    let words = third.messages.last().unwrap().text();
    let before = "until now:]\nUser: say it's 4711\nYou: it's 4711\nUser: say the second\nYou: the \
                  second\n[It goes on:]\n\n[The session now";
    assert!(words.contains(before), "{words}");
    assert!(third.messages[third.messages.len() - 2].text().contains("typed by the oak"));
}

/// A tool call that goes on in the session does so undisturbed, and the branch stays meanwhile.
#[tokio::test]
async fn talks_while_the_session_works() {
    let agent = agent().await;
    let id = session(&agent, "elm").await;
    agent.send(id, "the elm\nslow tool").await;
    for _ in 0..500 {
        // Its message, and the reply with the call.
        if agent.messages(id).await.len() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    ask(&agent, id, "say it's an elm").await;
    let first = asked(&agent, "say it's an elm", true);
    let last = first.messages.last().unwrap();
    let (_, result, is_error) = last.tool_results().next().unwrap();
    assert!(json!(result).to_string().contains("still busy with it") && !is_error);
    assert!(last.text().contains("The session now: It's working on"), "{}", last.text());
    assert!(last.text().contains("Its latest tool call: tooly_slow"), "{}", last.text());

    ask(&agent, id, "say it's still an elm").await;
    let second = asked(&agent, "say it's still an elm", true);
    assert_eq!(name(&second), name(&first));
    assert!(second.messages.last().unwrap().text().contains("The session now: It's working on"));
    assert!(agent.state.runs.is_running(id));
    assert_eq!(agent.messages(id).await.len(), 2);

    // Once it's over, there's a new branch.
    agent.state.runs.stop(id);
    agent.ended(id).await;
    ask(&agent, id, "say the elm stopped").await;
    let third = asked(&agent, "say the elm stopped", true);
    assert_ne!(name(&third), name(&first));
    assert!(third.messages.last().unwrap().text().contains("It's idle"));
}

/// Only tools that read are run, also when the user or the model wants others.
#[tokio::test]
async fn changes_nothing() {
    let agent = agent().await;
    std::fs::write(agent.shared().join("fir.md"), "The fir is green.").unwrap();
    let id = session(&agent, "fir").await;
    let answer = ask(&agent, id, "edit").await;
    assert_eq!(answer.text(), "edited", "the fake model's claim");
    assert_eq!(answer.data.0["looked_up"], json!([{ "name": "shared_write_file", "refused": true }]));
    assert!(!agent.shared().join("plan.md").exists());
    // A call that would wait for an approval doesn't run either: nobody is asked here.
    let answer = ask(&agent, id, "approve").await;
    assert_eq!(answer.data.0["looked_up"], json!([{ "name": "shared_list", "refused": true }]));
    assert!(agent.messages(id).await.is_empty());

    let answer = ask(&agent, id, "read fir.md").await;
    assert_eq!(answer.data.0["looked_up"], json!([{ "name": "shared_read_file", "refused": false }]));
    assert!(answer.text().starts_with("let me look\n\ngot ["), "{}", answer.text());
    assert!(answer.text().contains("The fir is green."), "{}", answer.text());
    // It stays in the branch.
    ask(&agent, id, "say what the fir is").await;
    let next = asked(&agent, "say what the fir is", true);
    assert_eq!(name(&next), name(&asked(&agent, "read fir.md", true)));
    let results = next.messages.iter().flat_map(|m| m.tool_results());
    assert!(results.last().is_some_and(|(_, r, _)| json!(r).to_string().contains("green")));
    assert_eq!(next.branch_of, None, "the session has no conversation to branch from");
}

/// The messages that the user's side sent to the session, or that wait in its queue.
async fn passed(agent: &Agent, id: i64) -> (Vec<String>, Vec<String>) {
    let sent = agent.messages(id).await.into_iter().filter(|message| message["role"] == "user");
    let sent = sent.filter_map(|message| Some(message["content"][0]["text"].as_str()?.to_owned()));
    let (_, queue) = agent.call("GET", &format!("/sessions/{id}/queue"), Some(1), None).await;
    let queue = queue.as_array().unwrap().iter();
    (sent.collect(), queue.map(|item| item["text"].as_str().unwrap().to_owned()).collect())
}

/// The last event of the kind.
fn last<'a>(events: &'a [Event], kind: &str) -> &'a Value {
    &events.iter().rfind(|event| event.kind == kind).unwrap_or_else(|| panic!("no {kind}")).data.0
}

/// What the user asks for is sent by itself, only as the message says, and the answer goes on with the
/// rest. The conversation then goes on from the same branch.
#[tokio::test]
async fn passes_on_while_talking() {
    let agent = agent().await;
    let id = session(&agent, "ash").await;
    let page = watch(&agent, id);
    let answer = ask(&agent, id, "say On it. And the birch?¶===¶slow tool").await;
    assert_eq!(answer.text(), "On it. And the birch?");
    assert_eq!(answer.data.0["message"], "slow tool");
    let first = asked(&agent, "On it. And the birch?", true);
    let events = acted(&agent, id).await;
    let started = last(&events, "action_started");
    assert_eq!((&started["name"], &started["text"]), (&json!(SEND_MESSAGE), &json!("slow tool")));
    let sent = last(&events, "message_sent");
    assert_eq!((&sent["text"], &sent["queued"]), (&json!("slow tool"), &json!(false)));
    assert_eq!(passed(&agent, id).await, (vec!["slow tool".to_owned()], vec![]));

    ask(&agent, id, "say about the birch").await;
    let second = asked(&agent, "say about the birch", true);
    assert_eq!(name(&second), name(&first));
    let words = second.messages.last().unwrap().text();
    assert!(words.contains("The session now: It's working on"), "{words}");
    assert!(words.ends_with("[The session got your message.]\nsay about the birch"), "{words}");

    // What's asked for meanwhile comes next.
    ask(&agent, id, "say Then that.¶===¶say done with the ash").await;
    let events = acted(&agent, id).await;
    assert_eq!(last(&events, "message_sent")["queued"], json!(true));
    let queued = vec!["say done with the ash".to_owned()];
    assert_eq!(passed(&agent, id).await, (vec!["slow tool".to_owned()], queued));
    ask(&agent, id, "say and the elder").await;
    let third = asked(&agent, "say and the elder", true);
    assert_eq!(name(&third), name(&first));
    assert!(third.messages.last().unwrap().text().contains("[Your message waits until"));
    drop(page);
}

/// Talking on holds a message until the next answer, which leaves, changes or withdraws it.
#[tokio::test]
async fn the_next_answer_decides_about_a_message() {
    let agent = agent().await;
    for (next, sent, ended) in [
        ("say Sure.", &["say one"][..], "message_sent"),
        ("say Changed.¶===¶say one and a half", &["say one and a half"], "message_sent"),
        ("say Never mind.¶===", &[], "action_cancelled"),
        ("honey, dinner", &["say one"], "message_sent"),
    ] {
        let id = session(&agent, "pine").await;
        let _page = watch(&agent, id);
        ask(&agent, id, "say On it.¶===¶say one").await;
        counting(&agent, id).await;
        say(&agent, id, next).await;
        tokio::time::sleep(COUNTDOWN * 2).await;
        let events = stored(&agent, id).await;
        assert_eq!(kinds(&events)[events.len() - 2..], ["action_held", "heard"]);
        assert!(agent.messages(id).await.is_empty(), "held: {next}");
        end_turn(&agent, id).await;
        let events = acted(&agent, id).await;
        let kept = asked(&agent, next, true).messages.last().unwrap().text();
        assert!(kept.contains("isn't sent yet: \"say one\""), "{kept}");
        let ends = events.iter().rfind(|event| event.kind == "message_sent" || event.ends_action());
        assert_eq!(ends.unwrap().kind, ended, "{next}");
        for _ in 0..500 {
            if passed(&agent, id).await.0.len() == sent.len() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(passed(&agent, id).await.0, sent, "{next}");
        if ended == "action_cancelled" {
            assert_eq!(last(&events, "action_cancelled")["by"], "answer");
        }
    }
}

/// A noise only holds a message until it's quiet again, and a failed answer until there's another.
#[tokio::test]
async fn a_noise_doesnt_stop_a_message() {
    let agent = agent().await;
    let id = session(&agent, "yucca").await;
    let _page = watch(&agent, id);
    ask(&agent, id, "say On it.¶===¶say it").await;
    counting(&agent, id).await;
    post(&agent, id, "cancel", None).await;
    post(&agent, id, "cancel", None).await;
    tokio::time::sleep(COUNTDOWN * 2).await;
    let events = stored(&agent, id).await;
    assert_eq!(kinds(&events).iter().filter(|kind| **kind == "action_held").count(), 1);
    ask(&agent, id, "fail").await;
    assert_eq!(end(&stored(&agent, id).await).0, "call_failed");
    assert!(agent.state.runs.voices.of(id).running.lock().await.held().is_some());
    ask(&agent, id, "say Fine.").await;
    counting(&agent, id).await;
    post(&agent, id, "cancel", None).await;
    end_turn(&agent, id).await;
    assert_eq!(last(&acted(&agent, id).await, "message_sent")["text"], "say it");
}

/// The user stops a message, and so does leaving the panel, also while it's held.
#[tokio::test]
async fn a_message_can_be_stopped() {
    let agent = agent().await;
    for by in ["user", "left", "gone", "gone while held"] {
        let id = session(&agent, by).await;
        let page = watch(&agent, id);
        ask(&agent, id, "say On it.¶===¶say it").await;
        let action = counting(&agent, id).await;
        if by == "gone while held" {
            post(&agent, id, "cancel", None).await;
        }
        if by.starts_with("gone") {
            drop(page);
        } else {
            let cancel = format!("actions/{action}/cancel");
            post(&agent, id, &cancel, Some(json!({ "by": by }))).await;
        }
        let events = acted(&agent, id).await;
        let wanted = if by == "user" { "user" } else { "left" };
        assert_eq!(end(&events), ("action_cancelled", &json!({ "action": action, "by": wanted })));
        tokio::time::sleep(COUNTDOWN * 2).await;
        assert!(agent.messages(id).await.is_empty(), "{by}");
        ask(&agent, id, "say what now").await;
        let told = asked(&agent, "say what now", true).messages.last().unwrap().text();
        let why = if by == "user" { "[The user stopped your message" } else { "as the voice panel was closed" };
        assert!(told.contains(why), "{told}");
    }
}

/// Stopped while an answer is written that has it in the next message, it doesn't come back with that.
#[tokio::test]
async fn a_stopped_message_doesnt_come_back() {
    let agent = agent().await;
    let id = session(&agent, "larch").await;
    let _page = watch(&agent, id);
    ask(&agent, id, "say On it.¶===¶say one").await;
    let action = counting(&agent, id).await;
    say(&agent, id, "sleep 300").await;
    end_turn(&agent, id).await;
    post(&agent, id, &format!("actions/{action}/cancel"), Some(json!({ "by": "user" }))).await;
    let events = stored(&agent, id).await;
    assert_eq!(kinds(&events)[events.len() - 2..], ["call_cancelled", "action_cancelled"]);
    end_turn(&agent, id).await;
    reply(&agent, id).await;
    let told = asked(&agent, "sleep 300", true).messages.last().unwrap().text();
    assert!(!told.contains("isn't sent yet") && told.contains("[The user stopped your message"), "{told}");
}

/// With a message left in the queue, that's the one that is sent, and the new one waits.
#[tokio::test]
async fn an_older_message_goes_first() {
    let agent = agent().await;
    let id = session(&agent, "linden").await;
    let _page = watch(&agent, id);
    sqlx::query("INSERT INTO queued_messages (session_id, kind, text, provider, model) VALUES (?, 'message', 'slow tool', 'fake', 'big')")
        .bind(id)
        .execute(&agent.db)
        .await
        .unwrap();
    ask(&agent, id, "say On it.¶===¶say new").await;
    assert_eq!(last(&acted(&agent, id).await, "message_sent")["queued"], json!(true));
    assert_eq!(passed(&agent, id).await, (vec!["slow tool".to_owned()], vec!["say new".to_owned()]));
}

/// A message that's held isn't sent once the user talks with the separate model, which can't change it.
#[tokio::test]
async fn a_held_message_ends_with_the_branch() {
    let agent = agent().await;
    let id = session(&agent, "hazel").await;
    let _page = watch(&agent, id);
    ask(&agent, id, "say On it.¶===¶say it").await;
    counting(&agent, id).await;
    post(&agent, id, "cancel", None).await;
    prefer(&agent, json!({ "talk_with": "model" })).await;
    ask(&agent, id, "say more").await;
    assert_eq!(last(&stored(&agent, id).await, "action_cancelled")["by"], "user");
    assert!(agent.messages(id).await.is_empty());
}

/// What was passed on isn't in the next draft, for a user who goes back to the separate model.
#[tokio::test]
async fn the_draft_starts_after_a_message() {
    let agent = agent().await;
    let id = session(&agent, "rowan").await;
    let _page = watch(&agent, id);
    ask(&agent, id, "say On it.¶===¶say it").await;
    acted(&agent, id).await;
    agent.ended(id).await;
    prefer(&agent, json!({ "talk_with": "model" })).await;
    ask(&agent, id, "say more").await;
    assert_eq!(draft(&agent, id).await, "Do: say more");
}

/// The panel is told whom the user talks with, and the older pages have the messages with their ends.
#[tokio::test]
async fn pages_have_the_messages() {
    let agent = agent().await;
    let id = session(&agent, "larch").await;
    let _page = watch(&agent, id);
    let read = follow(&agent, id, "", "event: ready").await;
    assert!(read.contains(r#""talk_with":"session""#), "{read}");
    ask(&agent, id, "say On it.¶===¶say it").await;
    let action = counting(&agent, id).await;
    post(&agent, id, &format!("actions/{action}/cancel"), Some(json!({ "by": "user" }))).await;
    let path = format!("/sessions/{id}/voice/thread?before={}", i64::MAX);
    let (_, page) = agent.call("GET", &path, Some(1), None).await;
    let kinds: Vec<_> = page["events"].as_array().unwrap().iter().map(|e| e["kind"].clone()).collect();
    assert_eq!(kinds, ["call_finished", "action_started", "action_cancelled"]);
}

/// Where what counts differs from what the provider was sent, it branches from the session again.
#[tokio::test]
async fn branches_again_when_words_dont_count() {
    let agent = agent().await;
    let id = session(&agent, "yew").await;
    ask(&agent, id, "say the yew").await;
    let first = asked(&agent, "say the yew", true);
    let ignored = ask(&agent, id, "the yew, honey").await;
    assert_eq!(ignored.not_for_me().len(), 1);
    ask(&agent, id, "say on with the yew").await;
    let next = asked(&agent, "say on with the yew", true);
    assert_ne!(name(&next), name(&first));
    assert!(next.messages.iter().all(|m| !m.text().contains("honey")));
    assert_eq!(next.messages.len(), 3);

    // It was for it after all.
    assert_eq!(for_me(&agent, id, ignored.call_id.unwrap(), "yes").await, StatusCode::NO_CONTENT);
    end_turn(&agent, id).await;
    assert_eq!(reply(&agent, id).await.text(), "yes, dear");

    // An answer that's cut off counts as far as it was read.
    say(&agent, id, "say a long yew story").await;
    end_turn(&agent, id).await;
    settled(&agent, id).await;
    read_aloud(&agent, id, "a long", "speech").await;
    ask(&agent, id, "say stop the yew").await;
    let last = asked(&agent, "say stop the yew", true).messages.last().unwrap().text();
    assert!(last.contains("[They cut you off after \"…a long\"]\nsay stop"), "{last}");
}

/// The separate model stays the default, and what's chosen is each user's own.
#[tokio::test]
async fn is_chosen_by_each_user() {
    let agent = Agent::new().await;
    let (_, now) = agent.call("GET", "/voice/preferences", Some(1), None).await;
    assert_eq!((&now["talk_with"], &now["session_effort"]), (&json!("model"), &json!("low")));
    let id = session(&agent, "voice").await;
    ask(&agent, id, "say hi").await;
    let events = stored(&agent, id).await;
    assert!(events.iter().all(|event| event.data.0["branch"].is_null()));

    let now = prefer(&agent, json!({ "talk_with": "session", "session_effort": "high" })).await;
    assert_eq!((&now["talk_with"], &now["session_effort"]), (&json!("session"), &json!("high")));
    let now = prefer(&agent, json!({ "speak": true })).await;
    assert_eq!((&now["talk_with"], &now["session_effort"]), (&json!("session"), &json!("high")));
    let (_, other) = agent.call("GET", "/voice/preferences", Some(2), None).await;
    assert_eq!(other["talk_with"], "model");
    for bad in [json!({ "session_effort": "huge" }), json!({ "talk_with": "nobody" })] {
        let (code, _) = agent.call("PATCH", "/voice/preferences", Some(1), Some(bad)).await;
        assert!(code.is_client_error(), "{code}");
    }
}

/// Without a model for the session, the answer fails with why.
#[tokio::test]
async fn says_that_the_session_has_no_model() {
    let agent = agent().await;
    let (_, made) = agent.call("POST", "/sessions", Some(1), Some(json!({ "title": "none" }))).await;
    let failed = ask(&agent, made["id"].as_i64().unwrap(), "say hi").await;
    assert_eq!(failed.data.0["error"], "choose a model for the session");
}

#[test]
fn asks_at_an_effort_the_model_has() {
    use Effort::{High, Low, Max, Medium};
    assert_eq!(effort("low", Some(&[Low, Medium, High])), Some(Low));
    assert_eq!(effort("max", Some(&[Low, High])), Some(High));
    assert_eq!(effort("low", Some(&[Max, Medium])), Some(Medium));
    assert_eq!(effort("low", Some(&[])), None);
    assert_eq!(effort("low", None), Some(Low), "the provider didn't say");
}

#[test]
fn hides_the_message() {
    assert_eq!(split_message("Fine.\n===\nFix it.\n\nSoon.\n"), ("Fine.\n", Some("Fix it.\n\nSoon.")));
    assert_eq!(split_message("Fine.\n==="), ("Fine.\n", Some("")), "it withdraws the last one");
    // While it may still come.
    assert_eq!(split_message("Fine.\n=="), ("Fine.\n", None));
    assert_eq!(split_message("a == b"), ("a == b", None));
}
