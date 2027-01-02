//! Side jobs against the fake provider, which keeps what it was asked.

use axum::http::StatusCode;
use brxsys_provider_api::MessagesRequest;
use brxsys_tool_api::Content;
use serde_json::{Value, json};

use crate::{
    agents,
    automations::tests::Agent,
    tools::Caller,
};

/// Starts a session of user 1 with its first message, and what else the call says.
async fn session(agent: &Agent, text: &str, more: Value) -> i64 {
    let mut start = json!({ "user": 1, "title": "parent", "text": text, "model": "fake-1" });
    start.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    let (code, started) = agent.call("POST", "/automations/sessions", None, Some(start)).await;
    assert_eq!(code, StatusCode::CREATED, "{started}");
    started["id"].as_i64().unwrap()
}

/// One that works in branches, and has said its first words.
async fn in_branches(agent: &Agent, text: &str) -> i64 {
    let id = session(agent, text, json!({ "work_in_branches": true })).await;
    agent.ended(id).await;
    id
}

/// The words that make the fake model start these side jobs and wait for them.
fn start(prompts: &[&str]) -> String {
    let inputs: Vec<_> = prompts
        .iter()
        .map(|prompt| {
            let input = json!({
                "title": prompt, "prompt": prompt, "model": "fake-1", "with_conversation": true,
            });
            input.to_string()
        })
        .collect();
    format!("start {}", inputs.join(", "))
}

/// Calls `agents_start` as the session's run would.
async fn start_now(agent: &Agent, session: i64, more: Value) -> Result<i64, String> {
    let mut input = json!({ "title": "job", "prompt": "say done", "model": "fake-1" });
    input.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    let context = agent.state.run_context();
    let caller = Caller {
        session,
        user: 1,
        unattended: false,
        provider: "fake",
        model: "fake-1",
        effort: None,
        call: "call",
        context: &context,
    };
    let output = agents::call(&caller, "start", input).await;
    let [Content::Text { text }] = &output.content[..] else { panic!("{output:?}") };
    match output.is_error {
        true => Err(text.clone()),
        false => Ok(serde_json::from_str::<Value>(text).unwrap()["id"].as_i64().unwrap()),
    }
}

/// Waits until the session's run has what it asks its model with.
async fn set_up(agent: &Agent, id: i64) {
    for _ in 0..500 {
        let run = agent.state.runs.active.lock().unwrap().get(&id).cloned();
        if run.is_some_and(|run| run.setup.get().is_some()) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the run of session {id} didn't start");
}

async fn listed(agent: &Agent) -> Vec<Value> {
    let (_, list) = agent.call("GET", "/sessions", Some(1), None).await;
    list.as_array().unwrap().clone()
}

async fn subagents(agent: &Agent, parent: i64) -> Vec<Value> {
    let mut list = listed(agent).await;
    list.retain(|session| session["parent_id"] == parent);
    list.sort_by_key(|session| session["id"].as_i64());
    list
}

async fn patch(agent: &Agent, id: i64, body: Value) -> StatusCode {
    agent.call("PATCH", &format!("/sessions/{id}"), Some(1), Some(body)).await.0
}

/// What the provider was asked in the session `id`, of the requests with these words.
fn asked(agent: &Agent, id: i64, words: &str) -> Vec<MessagesRequest> {
    let name = format!("agent-session-{id}");
    let asked = agent.asked.lock().unwrap();
    asked
        .iter()
        .filter(|request| request.session.as_deref() == Some(&name))
        .filter(|request| request.messages.iter().any(|message| message.text().contains(words)))
        .cloned()
        .collect()
}

fn text(message: &Value) -> String {
    let blocks = message["content"].as_array().unwrap();
    blocks.iter().filter_map(|block| block["text"].as_str()).collect()
}

/// Two side jobs at once start from the parent's conversation, and the parent only gets their answers.
#[tokio::test]
async fn they_know_the_conversation() {
    let agent = Agent::new().await;
    let id = in_branches(&agent, "the word is plum\nend").await;
    agent.send(id, &start(&["recall", "say two"])).await;
    assert_eq!(agent.ended(id).await["last_end"], "end_turn");

    let own = agent.messages(id).await;
    let answer = text(own.last().unwrap());
    assert!(answer.contains("the word is plum") && answer.contains("two"), "{answer}");
    let kinds: Vec<_> = own.iter().map(|m| m["content"][0]["type"].as_str().unwrap()).collect();
    assert_eq!(
        kinds,
        ["text", "text", "text", "tool_use", "tool_result", "tool_use", "tool_result", "text"]
    );

    let jobs = subagents(&agent, id).await;
    assert_eq!(jobs.len(), 2);
    let requests = asked(&agent, id, "the word is plum");
    let [_, starting, waiting, ..] = &requests[..] else { panic!("{}", requests.len()) };
    for (at, job) in jobs.iter().enumerate() {
        let job_id = job["id"].as_i64().unwrap();
        assert_eq!((&job["branch_at"], &job["work_in_branches"]), (&own[3]["id"], &json!(false)));
        assert_eq!(job["parent_call"], own[3]["content"][at]["id"]);
        let requests = asked(&agent, job_id, "the word is plum");
        let [first] = &requests[..] else { panic!("{}", requests.len()) };
        assert_eq!((&first.system, &first.tools), (&starting.system, &starting.tools));
        assert_eq!((&first.model, &first.branch_of), (&starting.model, &starting.session));
        // What the parent's model has read, its reply with the calls, and the job.
        assert_eq!(first.messages.len(), starting.messages.len() + 2);
        assert_eq!(first.messages[..first.messages.len() - 1], waiting.messages[..first.messages.len() - 1]);
        let last = first.messages.last().unwrap();
        let results: Vec<_> = last.tool_results().map(|(_, content, _)| json!(content).to_string()).collect();
        assert_eq!(results.len(), 2);
        assert!(results[1].contains("isn't finished"), "{results:?}");
        // The one before it had started already.
        assert_eq!(results[0].contains("isn't finished"), at == 0, "{results:?}");
        assert!(last.text().starts_with("[From here on you're in a side job"), "{}", last.text());
        assert!(last.text().contains(&format!("session of its own ({job_id})")));

        // Its own messages are only the job and what came after.
        let messages = agent.messages(job_id).await;
        assert_eq!(messages.len(), 2);
        let content = messages[0]["content"].as_array().unwrap();
        assert_eq!(content[2]["side_job"], id);
        assert_eq!(content[3]["text"], job["title"]);
    }
}

/// Later turns go on from there, as a conversation of its own.
#[tokio::test]
async fn they_go_on_after_their_answer() {
    let agent = Agent::new().await;
    let id = in_branches(&agent, "the word is quince\nend").await;
    agent.send(id, &start(&["say one"])).await;
    agent.ended(id).await;
    // Not of the side job's conversation.
    agent.send(id, "say later in the parent").await;
    agent.ended(id).await;
    let job = subagents(&agent, id).await[0]["id"].as_i64().unwrap();
    agent.send(job, "recall").await;
    agent.ended(job).await;
    assert_eq!(text(agent.messages(job).await.last().unwrap()), "the word is quince");
    let requests = asked(&agent, job, "the word is quince");
    let [first, second] = &requests[..] else { panic!("{}", requests.len()) };
    assert_eq!((&second.system, &second.tools), (&first.system, &first.tools));
    assert!(second.messages.starts_with(&first.messages));
    assert_eq!(second.branch_of, None);
    assert!(!json!(second.messages).to_string().contains("later in the parent"));
}

/// The model sees the parent's tools, but those subagents don't have aren't run.
#[tokio::test]
async fn tools_of_sessions_are_refused() {
    let agent = Agent::new().await;
    let id = in_branches(&agent, "the word is medlar\nend").await;
    let ui = r#"ui {"package":"showy","ui":"value"}"#;
    agent.send(id, &start(&[&start(&["say deeper"]), ui])).await;
    agent.ended(id).await;
    let jobs = subagents(&agent, id).await;
    assert_eq!(jobs.len(), 2);
    for job in &jobs {
        let messages = agent.messages(job["id"].as_i64().unwrap()).await;
        let result = &messages[2]["content"][0];
        assert_eq!(result["is_error"], true, "{result}");
        let why = result["content"][0]["text"].as_str().unwrap();
        assert!(why.contains("in a side job"), "{why}");
        assert_eq!(job["last_end"], "end_turn");
    }
    assert_eq!(listed(&agent).await.len(), 3);
}

/// It needs the parent's model, and a session that works in branches.
#[tokio::test]
async fn refuses_another_model_and_a_session_without_branches() {
    let agent = Agent::new().await;
    let with = json!({ "with_conversation": true });
    let on = session(&agent, "hang", json!({ "work_in_branches": true })).await;
    set_up(&agent, on).await;
    let other = json!({ "with_conversation": true, "model": "fake-2" });
    let err = start_now(&agent, on, other).await.unwrap_err();
    assert!(err.contains("must run on this session's model, fake-1"), "{err}");
    // Without the conversation, any.
    let plain = json!({ "with_conversation": false, "model": "fake-2" });
    let plain = start_now(&agent, on, plain).await.unwrap();
    agent.ended(plain).await;
    let request = asked(&agent, plain, "say done").pop().unwrap();
    assert!(request.system.unwrap().contains("You are a subagent of session"));
    assert_eq!((request.messages.len(), request.branch_of), (1, None));

    let off = session(&agent, "hang", json!({})).await;
    set_up(&agent, off).await;
    for with in [with, json!({ "with_conversation": false })] {
        let err = start_now(&agent, off, with).await.unwrap_err();
        assert!(err.contains("doesn't work in branches"), "{err}");
    }
    assert!(subagents(&agent, off).await.is_empty());
    for id in [on, off] {
        agent.state.runs.stop(id);
        agent.ended(id).await;
    }
}

/// Whether the model was offered side jobs in the session's last request with these words.
fn offered(agent: &Agent, id: i64, words: &str) -> bool {
    let request = asked(agent, id, words).pop().unwrap();
    let start = request.tools.into_iter().find(|tool| tool.name == "agents_start").unwrap();
    let parameter = start.input_schema["properties"].get("with_conversation").is_some();
    assert_eq!(start.description.contains("with_conversation"), parameter);
    parameter
}

/// New sessions take the settings' default unless they say otherwise, and subagents have no switch.
#[tokio::test]
async fn the_switch_has_a_default() {
    let agent = Agent::new().await;
    let switch = |list: Vec<Value>, id: i64| {
        let session = list.into_iter().find(|session| session["id"] == id).unwrap();
        session["work_in_branches"].clone()
    };
    let id = session(&agent, "say sorb one", json!({})).await;
    agent.ended(id).await;
    assert_eq!(switch(listed(&agent).await, id), false);
    assert!(!offered(&agent, id, "say sorb one"));

    let bad = json!({ "work_in_branches": "yes" });
    let (code, _) = agent.call("PATCH", "/settings", Some(1), Some(bad)).await;
    assert_eq!(code, StatusCode::BAD_REQUEST);
    let on = json!({ "work_in_branches": true });
    let (_, settings) = agent.call("PATCH", "/settings", Some(1), Some(on)).await;
    assert_eq!(settings["work_in_branches"], true);
    // A session there was before stays as it is.
    assert_eq!(switch(listed(&agent).await, id), false);
    let id = session(&agent, "say sorb two", json!({})).await;
    agent.ended(id).await;
    assert!(offered(&agent, id, "say sorb two"));
    let off = session(&agent, "say sorb three", json!({ "work_in_branches": false })).await;
    agent.ended(off).await;
    assert!(!offered(&agent, off, "say sorb three"));
    for (body, on) in [(json!({}), true), (json!({ "work_in_branches": false }), false)] {
        let mut new = json!({ "title": "t" });
        new.as_object_mut().unwrap().extend(body.as_object().unwrap().clone());
        let (_, made) = agent.call("POST", "/sessions", Some(1), Some(new)).await;
        assert_eq!(made["work_in_branches"], on);
    }

    agent.send(id, &start(&["say sub"])).await;
    agent.ended(id).await;
    let job = subagents(&agent, id).await[0].clone();
    assert_eq!(job["work_in_branches"], false);
    let code = patch(&agent, job["id"].as_i64().unwrap(), json!({ "work_in_branches": true })).await;
    assert_eq!(code, StatusCode::BAD_REQUEST);
}

/// Changed during a run, the switch counts from the next one on.
#[tokio::test]
async fn the_switch_counts_from_the_next_run() {
    let agent = Agent::new().await;
    let with = json!({ "with_conversation": true });
    let id = session(&agent, "rowan\nhang", json!({})).await;
    set_up(&agent, id).await;
    assert_eq!(patch(&agent, id, json!({ "work_in_branches": true })).await, StatusCode::OK);
    start_now(&agent, id, with.clone()).await.unwrap_err();
    agent.state.runs.stop(id);
    agent.ended(id).await;

    agent.send(id, "rowan again\nhang").await;
    set_up(&agent, id).await;
    assert_eq!(patch(&agent, id, json!({ "work_in_branches": false })).await, StatusCode::OK);
    let job = start_now(&agent, id, with.clone()).await.unwrap();
    agent.ended(job).await;
    assert_eq!(text(agent.messages(job).await.last().unwrap()), "done");
    agent.state.runs.stop(id);
    agent.ended(id).await;

    agent.send(id, "say rowan at last").await;
    agent.ended(id).await;
    assert!(!offered(&agent, id, "say rowan at last"));
}

/// A side job that fills its context keeps its job word for word, and not its parent's request.
#[tokio::test]
async fn a_compaction_keeps_the_job() {
    let agent = Agent::new().await;
    let id = in_branches(&agent, "the word is damson\nend").await;
    agent.send(id, &start(&["dig"])).await;
    agent.ended(id).await;
    let job = subagents(&agent, id).await[0]["id"].as_i64().unwrap();
    let messages = agent.messages(job).await;
    assert_eq!(text(messages.last().unwrap()), "counted");
    let summary = messages.iter().find(|m| m["content"][0]["compaction"] == true).unwrap();
    let kept = &summary["content"].as_array().unwrap()[1..];
    assert_eq!(kept.len(), 1, "{summary}");
    let kept = kept[0]["text"].as_str().unwrap();
    assert!(kept.contains("you're in a side job") && kept.ends_with("dig"), "{kept}");
    assert!(!kept.contains("damson"));
}
