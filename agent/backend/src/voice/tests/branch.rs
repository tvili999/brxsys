//! Talking with a branch of the session.

use super::*;
use crate::{
    automations::tests::ASKED,
    voice::branch::{effort, split_send},
};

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
fn asked(words: &str, in_branch: bool) -> MessagesRequest {
    let asked = ASKED.lock().unwrap();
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
    let own = asked("read oak.md", false);

    let answer = ask(&agent, id, "say it's 4711").await;
    assert_eq!(answer.text(), "it's 4711");
    let first = asked("say it's 4711", true);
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
    // The draft is written as before.
    assert_eq!(finished(&events, Purpose::Draft), "Do: say it's 4711");
    assert!(request(&agent, id, Purpose::Draft).await.system.unwrap().contains("Title: oak"));

    // The branch goes on.
    ask(&agent, id, "say the second").await;
    let second = asked("say the second", true);
    assert_eq!(name(&second), name(&first));
    assert!(second.messages.starts_with(&first.messages));
    let said: Vec<_> = second.messages[first.messages.len()..].iter().map(|m| m.text()).collect();
    assert_eq!(said, ["it's 4711", "[The user speaks English. Answer in English.]\n\nsay the second"]);

    // The session goes on without it, and then there's a new branch, from there.
    agent.send(id, "say typed by the oak").await;
    agent.ended(id).await;
    let typed = json!(asked("say typed by the oak", false).messages).to_string();
    assert!(!typed.contains("spoken") && !typed.contains("the second"), "{typed}");
    ask(&agent, id, "say the third").await;
    let third = asked("say the third", true);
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
    let first = asked("say it's an elm", true);
    let last = first.messages.last().unwrap();
    let (_, result, is_error) = last.tool_results().next().unwrap();
    assert!(json!(result).to_string().contains("still busy with it") && !is_error);
    assert!(last.text().contains("The session now: It's working on"), "{}", last.text());
    assert!(last.text().contains("Its latest tool call: tooly_slow"), "{}", last.text());

    ask(&agent, id, "say it's still an elm").await;
    let second = asked("say it's still an elm", true);
    assert_eq!(name(&second), name(&first));
    assert!(second.messages.last().unwrap().text().contains("The session now: It's working on"));
    assert!(agent.state.runs.is_running(id));
    assert_eq!(agent.messages(id).await.len(), 2);

    // Once it's over, there's a new branch.
    agent.state.runs.stop(id);
    agent.ended(id).await;
    ask(&agent, id, "say the elm stopped").await;
    let third = asked("say the elm stopped", true);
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
    let next = asked("say what the fir is", true);
    assert_eq!(name(&next), name(&asked("read fir.md", true)));
    let results = next.messages.iter().flat_map(|m| m.tool_results());
    assert!(results.last().is_some_and(|(_, r, _)| json!(r).to_string().contains("green")));
    assert_eq!(next.branch_of, None, "the session has no conversation to branch from");
}

/// It has no tool for sending the draft, and asks for it with a word that the user doesn't see.
#[tokio::test]
async fn sends_the_draft_when_told() {
    let agent = agent().await;
    let id = session(&agent, "ash").await;
    let page = watch(&agent, id);
    ask(&agent, id, "say import the ash").await;
    say(&agent, id, "send it").await;
    end_turn(&agent, id).await;
    counting(&agent, id).await;
    let events = stored(&agent, id).await;
    let last = events.iter().rfind(|e| e.kind == "call_finished" && e.is_for(Purpose::Reply)).unwrap();
    assert_eq!((last.text(), &last.data.0["tool"]), ("", &json!(SEND_DRAFT)));
    // Talked on, nothing is sent, and the model hears of it.
    ask(&agent, id, "say no to the ash").await;
    let next = asked("say no to the ash", true);
    let said: Vec<_> = next.messages.iter().map(|m| m.text()).collect();
    assert_eq!(said[said.len() - 2], "[Send it]");
    assert!(said.last().unwrap().contains("The user stopped it. Nothing was sent"), "{said:?}");
    assert!(agent.messages(id).await.is_empty());

    say(&agent, id, "send it").await;
    end_turn(&agent, id).await;
    let events = acted(&agent, id).await;
    assert_eq!(end(&events).0, "sent", "{:?}", kinds(&events));
    drop(page);
}

/// Where what counts differs from what the provider was sent, it branches from the session again.
#[tokio::test]
async fn branches_again_when_words_dont_count() {
    let agent = agent().await;
    let id = session(&agent, "yew").await;
    ask(&agent, id, "say the yew").await;
    let first = asked("say the yew", true);
    let ignored = ask(&agent, id, "the yew, honey").await;
    assert_eq!(ignored.not_for_me().len(), 1);
    ask(&agent, id, "say on with the yew").await;
    let next = asked("say on with the yew", true);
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
    let last = asked("say stop the yew", true).messages.last().unwrap().text();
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
fn hides_the_word_for_sending() {
    assert_eq!(split_send("[Send it]\n"), ("", true));
    assert_eq!(split_send("Fine. [send it]"), ("Fine. ", true));
    // While it may still come.
    assert_eq!(split_send("Fine. [sen"), ("Fine. ", false));
    assert_eq!(split_send("Fine. [seven]"), ("Fine. [seven]", false));
    assert_eq!(split_send("Őszi [é"), ("Őszi [é", false));
    assert_eq!(split_send("[send it] later"), ("[send it] later", false));
}
