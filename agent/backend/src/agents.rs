//! The agent's tools for subagents: sessions a session's run starts to do one job for it, which
//! run beside it and report back (`agents_start`, `agents_wait`, `agents_stop`). A subagent is an
//! ordinary session of the user's, in its parent's folder with its parent's approvals, marked with
//! `parent_id`; its run gets a preamble saying what it's for, and no tools to start subagents of
//! its own (see `runs.rs`). In a session that works in branches it may instead start from the
//! session's whole conversation (`with_conversation`, see `runs/side_job.rs`). Its approvals wait in
//! its own session, like any session's.
//!
//! How many subagents may run at once, per session and in all, is in the agent's settings (see
//! `settings.rs`). A subagent goes on when its parent's answer ends, and still counts towards both
//! limits. Its report isn't delivered by itself: a later answer of the parent gets it with
//! `agents_wait`. Stopping the parent's run stops it, whichever answer started it, and deleting the
//! parent deletes it. The package that started the parent can stop it too (see `Runs::end_subagents`).

use std::{future::Future, pin::Pin, time::Duration};

use brxsys_provider_api::{Effort, Model};
use brxsys_tool_api::{ToolDefinition, ToolOutput};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    AppState,
    error::ApiError,
    providers::Provider,
    runs::{Outcome, SideJob},
    sessions::{self, Message, ModelChoice, Sender},
    settings,
    tools::Caller,
    user::User,
};

/// What the tools' names start with, as a package's name would.
pub const NAME: &str = "agents";
/// The longest `agents_wait` waits, in seconds.
const MAX_WAIT_SECS: u64 = 600;
/// What a subagent's report is cut to, for its parent.
const MAX_REPORT_CHARS: usize = 20_000;

/// What `agents_start`'s description adds in a session that works in branches.
const WITH_CONVERSATION: &str = "With with_conversation, the subagent is a side job: a branch of this \
session that already knows the whole conversation, all that you've read and done included. Only its \
answer comes back, so what it reads doesn't fill your context. It pays off for a job that reads or \
tries out a lot, has a short answer, and needs what was said or found here: then the prompt only says \
what to do and what to answer. It must run on this session's model. A job that needs none of the \
conversation is better as a normal subagent, which starts with an empty context.";

/// The tools, with the models the providers have now for `agents_start`. With `branches`, that can also
/// give a subagent the conversation.
pub fn definitions(providers: &[Provider], branches: bool) -> Vec<ToolDefinition> {
    let models: Vec<String> = providers
        .iter()
        .flat_map(|provider| {
            provider
                .models
                .iter()
                .map(move |model| describe_model(provider, model))
        })
        .collect();
    let models = match models.is_empty() {
        true => "(there are no models now)".to_owned(),
        false => models.join("\n"),
    };
    let side_jobs = match branches {
        true => format!("{WITH_CONVERSATION}\n\n"),
        false => String::new(),
    };
    let mut tools = vec![
        ToolDefinition {
            name: "start".into(),
            description: format!(
                "Start a subagent: another agent, in a session of its own, that does one job for \
                 you and reports back, while you go on. It has your tools (but can't start \
                 subagents) and your approval rules, and can't ask the user anything: give it \
                 everything it needs in the prompt, and say what its report should hold. Returns \
                 its session id at once; get its report with agents_wait.\n\nA subagent goes on \
                 after your answer ends, but its report isn't delivered by itself, and its end \
                 doesn't start a new answer: wait for it before you end yours when you need the \
                 report for it, else get it with agents_wait in a later answer. When the user \
                 stops your answer, your subagents stop too.\n\nSubagents pay off \
                 for independent jobs that can run at the same time, and for big explorations \
                 (searching a codebase, reading many files) whose details you don't need, only \
                 the result. They don't for small jobs, or when several of them would edit the \
                 same files. How many may run at once is limited.\n\n{side_jobs}The models (by \
                 id, with their provider and what they're good for):\n{models}"
            ),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "title": {
                        "type": "string",
                        "description": "What it does, in a few words: its session's title.",
                    },
                    "prompt": {
                        "type": "string",
                        "description": "Its job, complete: what to do, where, what it needs to \
                                        know, and what to report.",
                    },
                    "model": { "type": "string", "description": "A model id from the list." },
                    "effort": {
                        "type": "string",
                        "description": "How hard it thinks, one of the model's efforts; yours \
                                        by default, when the model has it.",
                    },
                },
                "required": ["title", "prompt", "model"],
                "additionalProperties": false,
            }),
            requires_approval: false,
        },
        ToolDefinition {
            name: "wait".into(),
            description: format!(
                "Wait for subagents you started to finish, up to timeout_s seconds (at most \
                 {MAX_WAIT_SECS}). Returns each one's status (running, waiting_for_approval, \
                 done, failed, stopped, or deleted when the user deleted its session) and, for \
                 those that finished, their last message: their report. One waiting for approval \
                 waits for the user in its own session."
            ),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "ids": {
                        "type": "array",
                        "items": { "type": "integer" },
                        "description": "The subagents' session ids.",
                    },
                    "timeout_s": {
                        "type": "integer",
                        "description": "How long to wait at most, in seconds.",
                    },
                },
                "required": ["ids", "timeout_s"],
                "additionalProperties": false,
            }),
            requires_approval: false,
        },
        ToolDefinition {
            name: "stop".into(),
            description: "Stop a subagent you started. What it did so far stays done.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer", "description": "The subagent's session id." },
                },
                "required": ["id"],
                "additionalProperties": false,
            }),
            requires_approval: false,
        },
    ];
    if branches {
        tools[0].input_schema["properties"]["with_conversation"] = json!({
            "type": "boolean",
            "description": "Makes it a side job that knows this whole conversation. The model must \
                            be this session's; the effort may differ. False by default.",
        });
    }
    tools
}

/// A model in one line, for the list in `agents_start`'s description.
fn describe_model(provider: &Provider, model: &Model) -> String {
    let mut line = format!("- {} ({}, {}", model.id, model.name, provider.name);
    if !model.efforts.is_empty() {
        let efforts: Vec<&str> = model.efforts.iter().map(|effort| effort.as_str()).collect();
        line.push_str(&format!("; efforts: {}", efforts.join(", ")));
    }
    line.push(')');
    if let Some(hint) = &model.hint {
        line.push_str(&format!(": {hint}"));
    }
    line
}

#[derive(Deserialize)]
struct StartInput {
    title: String,
    prompt: String,
    model: String,
    #[serde(default)]
    effort: Option<String>,
    /// Only in a session that works in branches: elsewhere it's refused, whatever it says.
    #[serde(default)]
    with_conversation: Option<bool>,
}

#[derive(Deserialize)]
struct WaitInput {
    ids: Vec<i64>,
    timeout_s: u64,
}

#[derive(Deserialize)]
struct StopInput {
    id: i64,
}

/// Boxed, as starting a subagent starts a run, whose tools include this one: the future's type
/// can't contain itself.
pub fn call<'a>(
    caller: &'a Caller<'a>,
    name: &'a str,
    input: Value,
) -> Pin<Box<dyn Future<Output = ToolOutput> + Send + 'a>> {
    Box::pin(call_now(caller, name, input))
}

async fn call_now(caller: &Caller<'_>, name: &str, input: Value) -> ToolOutput {
    let output = match name {
        "start" => match serde_json::from_value(input) {
            Ok(input) => start(caller, input).await,
            Err(err) => Err(format!("invalid input: {err}")),
        },
        "wait" => match serde_json::from_value(input) {
            Ok(input) => wait(caller, input).await,
            Err(err) => Err(format!("invalid input: {err}")),
        },
        "stop" => match serde_json::from_value(input) {
            Ok(input) => stop(caller, input).await,
            Err(err) => Err(format!("invalid input: {err}")),
        },
        _ => Err(format!("there's no tool called {name}")),
    };
    match output {
        Ok(output) => ToolOutput::text(serde_json::to_string_pretty(&output).unwrap_or_default()),
        Err(err) => ToolOutput::error(err),
    }
}

/// What the agent has, as the API's handlers take it.
fn state(caller: &Caller<'_>) -> AppState {
    let context = caller.context;
    AppState {
        db: context.db.clone(),
        providers: context.providers.clone(),
        tools: context.tools.clone(),
        runs: context.runs.clone(),
    }
}

/// The error as the model reads it.
fn api_error(err: ApiError) -> String {
    match err {
        ApiError::BadRequest(message)
        | ApiError::Conflict(message)
        | ApiError::Forbidden(message) => message,
        ApiError::NotFound => "session not found".into(),
        ApiError::Unauthorized => "a signed-in user is required".into(),
        ApiError::Internal(err) => {
            tracing::error!(%err, "internal error in an agents tool");
            "internal error".into()
        }
    }
}

async fn start(caller: &Caller<'_>, input: StartInput) -> Result<Value, String> {
    let state = state(caller);
    let side_job = match input.with_conversation {
        Some(with) => with.then_some(SideJob::of(caller.context, caller.session).await?),
        None => None,
    };
    let providers = state.providers.list().await;
    let model = choose_model(&providers, caller, &input.model, input.effort.as_deref())?;
    let same_model = model.provider.as_deref() == Some(caller.provider)
        && model.model.as_deref() == Some(caller.model);
    if side_job.is_some() && !same_model {
        return Err(format!(
            "a subagent with the conversation must run on this session's model, {}: give that one, \
             or start it without with_conversation",
            caller.model
        ));
    }
    let user = User(caller.user);
    let runs = &state.runs;
    // Counting and starting in one go, so two starts don't both take the last place.
    let _starting = runs.subagent_starts.lock().await;
    if !runs.may_start_subagents(caller.session) {
        return Err("this session's work is over, as the package that started it said, so it can't \
                    start subagents any more in this answer"
            .into());
    }
    let limits = settings::load(&state.db).await.map_err(api_error)?;
    let own = runs.running_subagents(Some(caller.session));
    if own as i64 >= limits.max_subagents_per_session {
        return Err(format!(
            "this session has {own} subagents running, the most it may have at once \
             (max_subagents_per_session in the agent's settings): wait for one to finish first"
        ));
    }
    let all = runs.running_subagents(None);
    if all as i64 >= limits.max_subagents {
        return Err(format!(
            "{all} subagents are running, the most there may be at once in all sessions \
             (max_subagents in the agent's settings): wait for one to finish first"
        ));
    }
    let session = sessions::insert_subagent(
        &state,
        user,
        caller.session,
        caller.call,
        &input.title,
        model.clone(),
        side_job.as_ref().map(|job| job.at),
    )
    .await
    .map_err(api_error)?;
    let prompt = &input.prompt;
    let sender = side_job.as_ref().map_or(Sender::User, Sender::Parent);
    let events =
        sessions::start_turn(&state, user, session.id, prompt, Vec::new(), model.clone(), sender)
            .await;
    let events = match events {
        Ok(events) => events,
        Err(err) => {
            // A subagent that never got its job is of no use to anyone.
            let _ = sessions::remove(&state, user, session.id).await;
            return Err(api_error(err));
        }
    };
    // The run goes on by itself; its parent hears of it through `Runs`.
    tokio::spawn(events.for_each(|_| async {}));
    tracing::info!(
        session = session.id,
        parent = caller.session,
        "started a subagent"
    );
    Ok(json!({
        "id": session.id,
        "model": model.model,
        "effort": model.effort,
    }))
}

/// The model `wanted` (by id, or else by name, case aside), from the caller's provider if it has
/// it, else from whichever has; its effort is the one asked for, else the caller's when the model
/// takes it.
fn choose_model(
    providers: &[Provider],
    caller: &Caller<'_>,
    wanted: &str,
    effort: Option<&str>,
) -> Result<ModelChoice, String> {
    let wanted = wanted.trim();
    let ordered = providers
        .iter()
        .filter(|provider| provider.id == caller.provider)
        .chain(providers.iter().filter(|p| p.id != caller.provider));
    let candidates: Vec<(&Provider, &Model)> = ordered
        .flat_map(|provider| provider.models.iter().map(move |model| (provider, model)))
        .collect();
    let found = candidates
        .iter()
        .find(|(_, model)| model.id == wanted)
        .or_else(|| {
            candidates
                .iter()
                .find(|(_, model)| model.name.eq_ignore_ascii_case(wanted))
        });
    let Some((provider, model)) = found else {
        let ids: Vec<&str> = candidates.iter().map(|(_, model)| &*model.id).collect();
        return Err(match ids.is_empty() {
            true => format!("there's no model called {wanted}, nor any other now"),
            false => format!(
                "there's no model called {wanted}; the models are: {}",
                ids.join(", ")
            ),
        });
    };
    let effort = match effort.map(str::trim).filter(|effort| !effort.is_empty()) {
        Some(effort) => {
            let parsed = Effort::parse(effort).filter(|effort| model.efforts.contains(effort));
            let Some(parsed) = parsed else {
                let efforts: Vec<&str> = model.efforts.iter().map(|e| e.as_str()).collect();
                return Err(match efforts.is_empty() {
                    true => format!("{} takes no effort", model.id),
                    false => format!(
                        "{} has no effort {effort}; its efforts are: {}",
                        model.id,
                        efforts.join(", ")
                    ),
                });
            };
            Some(parsed)
        }
        None => caller
            .effort
            .filter(|effort| model.efforts.contains(effort)),
    };
    Ok(ModelChoice {
        provider: Some(provider.id.clone()),
        model: Some(model.id.clone()),
        effort: effort.map(|effort| effort.as_str().to_owned()),
    })
}

/// A subagent as `agents_wait` tells of it.
#[derive(Serialize, Debug)]
struct Report {
    id: i64,
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    /// Its last message, for one that ended.
    #[serde(skip_serializing_if = "Option::is_none")]
    report: Option<String>,
}

async fn wait(caller: &Caller<'_>, input: WaitInput) -> Result<Value, String> {
    if input.ids.is_empty() {
        return Err("give the ids of the subagents to wait for".into());
    }
    let state = state(caller);
    for &id in &input.ids {
        match ensure_subagent(&state, caller, id).await {
            // Deleted already: told of below, like one deleted while waiting.
            Err(Refused::Missing) => {}
            other => other.map_err(String::from)?,
        }
    }
    let deadline =
        tokio::time::Instant::now() + Duration::from_secs(input.timeout_s.min(MAX_WAIT_SECS));
    // Subscribed before looking, so an end in between isn't missed.
    let mut ended = state.runs.ended();
    loop {
        ended.borrow_and_update();
        if !input.ids.iter().any(|&id| state.runs.is_running(id)) {
            break;
        }
        tokio::select! {
            changed = ended.changed() => if changed.is_err() { break },
            () = tokio::time::sleep_until(deadline) => break,
        }
    }
    let mut reports = Vec::new();
    for &id in &input.ids {
        // One that's gone doesn't cost the others' reports.
        let report = match report(&state, caller, id).await {
            Err(ApiError::NotFound) => Report {
                id,
                status: "deleted",
                error: Some(format!(
                    "session {id} doesn't exist (any more): it was deleted, or never was a \
                     subagent"
                )),
                report: None,
            },
            other => other.map_err(api_error)?,
        };
        reports.push(report);
    }
    Ok(json!({
        "subagents": reports,
        "note": "A report is the subagent's last message, cut to 20000 characters; sessions_read \
                 has its whole session.",
    }))
}

/// How the subagent is now, with its last message when it ended; not found once it's deleted.
async fn report(state: &AppState, caller: &Caller<'_>, id: i64) -> Result<Report, ApiError> {
    if state.runs.is_running(id) {
        let status = match state.runs.is_waiting(id) {
            true => "waiting_for_approval",
            false => "running",
        };
        return Ok(Report {
            id,
            status,
            error: None,
            report: None,
        });
    }
    let (end, error) = sessions::last_end(&state.db, id).await?;
    let (_, messages) = sessions::transcript(&state.db, User(caller.user), id).await?;
    let status = match &end {
        Some(end) => Outcome::subagent_status(end),
        None => "stopped",
    };
    let error = match end.as_deref() {
        Some("round_limit") => Some("it reached the limit of rounds of tool calls".into()),
        _ => error,
    };
    Ok(Report {
        id,
        status,
        error,
        report: Some(cut(&last_text(&messages))),
    })
}

/// The text of the last reply that has any.
fn last_text(messages: &[Message]) -> String {
    messages
        .iter()
        .rev()
        .filter(|message| message.role == "assistant")
        .map(|message| {
            let texts: Vec<&str> = message
                .content
                .as_array()
                .into_iter()
                .flatten()
                .filter(|block| block["type"] == "text")
                .filter_map(|block| block["text"].as_str())
                .collect();
            texts.join("\n\n")
        })
        .find(|text| !text.trim().is_empty())
        .unwrap_or_default()
}

/// The report cut to its limit, saying so.
fn cut(text: &str) -> String {
    if text.chars().count() <= MAX_REPORT_CHARS {
        return text.to_owned();
    }
    let kept: String = text.chars().take(MAX_REPORT_CHARS).collect();
    format!("{kept}\n\n[cut short here; sessions_read has the whole of it]")
}

async fn stop(caller: &Caller<'_>, input: StopInput) -> Result<Value, String> {
    let state = state(caller);
    ensure_subagent(&state, caller, input.id).await?;
    let running = state.runs.is_running(input.id);
    state.runs.stop(input.id);
    Ok(json!({
        "id": input.id,
        "stopped": running,
        "note": match running {
            true => "It stops now; what it did so far stays done.",
            false => "It wasn't running.",
        },
    }))
}

/// Why a session can't be waited on or stopped.
enum Refused {
    /// There's no such session of the user's (any more).
    Missing,
    /// It isn't a subagent of the caller's session, or looking failed.
    Other(String),
}

impl From<Refused> for String {
    fn from(refused: Refused) -> Self {
        match refused {
            Refused::Missing => "session not found: it was deleted, or never was".into(),
            Refused::Other(message) => message,
        }
    }
}

/// An error unless the session is a subagent the caller's session started.
async fn ensure_subagent(state: &AppState, caller: &Caller<'_>, id: i64) -> Result<(), Refused> {
    let session = sessions::get_owned(state, User(caller.user), id).await;
    match session {
        Ok(session) if session.parent_id == Some(caller.session) => Ok(()),
        Ok(_) => Err(Refused::Other(format!(
            "session {id} isn't a subagent this session started"
        ))),
        Err(ApiError::NotFound) => Err(Refused::Missing),
        Err(err) => Err(Refused::Other(api_error(err))),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::time::Instant;

    use axum::{body::Body, http::Request, http::StatusCode};
    use brxsys_tool_api::Content;
    use tower::ServiceExt;

    use super::*;
    use crate::{
        automations::tests::{Agent, CANCELLED, TOOL_CALLS},
        runs,
    };

    /// Starts a session for user 1 whose run answers `text`, e.g. `hang` to keep running.
    async fn parent(agent: &Agent, text: &str) -> i64 {
        let start = json!({ "user": 1, "title": "parent", "text": text, "model": "fake-1" });
        let (code, started) = agent
            .call("POST", "/automations/sessions", None, Some(start))
            .await;
        assert_eq!(code, StatusCode::CREATED, "{started}");
        started["id"].as_i64().unwrap()
    }

    /// Calls one of the tools as the session's run would; its text, or the error's.
    async fn tool(agent: &Agent, session: i64, name: &str, input: Value) -> Result<Value, String> {
        let context: runs::Context = agent.state.run_context();
        let caller = Caller {
            session,
            user: 1,
            unattended: false,
            provider: "fake",
            model: "fake-1",
            effort: None,
            call: "call-agents",
            context: &context,
        };
        let output = call(&caller, name, input).await;
        let text = match &output.content[..] {
            [Content::Text { text }] => text.clone(),
            other => panic!("unexpected output {other:?}"),
        };
        match output.is_error {
            true => Err(text),
            false => Ok(serde_json::from_str(&text).unwrap()),
        }
    }

    pub(crate) async fn start(agent: &Agent, parent: i64, prompt: &str) -> Result<i64, String> {
        let input = json!({ "title": "job", "prompt": prompt, "model": "fake-1" });
        let started = tool(agent, parent, "start", input).await?;
        assert_eq!(started["model"], "fake-1");
        Ok(started["id"].as_i64().unwrap())
    }

    /// What `agents_wait` says of each id, as (status, report).
    async fn wait(agent: &Agent, parent: i64, ids: &[i64], timeout_s: u64) -> Vec<(String, Value)> {
        let waited = tool(
            agent,
            parent,
            "wait",
            json!({ "ids": ids, "timeout_s": timeout_s }),
        )
        .await
        .unwrap();
        assert!(waited["note"].as_str().unwrap().contains("sessions_read"));
        waited["subagents"]
            .as_array()
            .unwrap()
            .iter()
            .map(|report| {
                let status = report["status"].as_str().unwrap().to_owned();
                (status, report["report"].clone())
            })
            .collect()
    }

    async fn sessions(agent: &Agent) -> Vec<Value> {
        let (code, list) = agent.call("GET", "/sessions", Some(1), None).await;
        assert_eq!(code, StatusCode::OK);
        list.as_array().unwrap().clone()
    }

    /// The start of the session's events, as a page attaching to its run gets them.
    async fn events(agent: &Agent, id: i64) -> String {
        let request = Request::get(format!("/api/sessions/{id}/events"))
            .header("x-brxsys-user", "1")
            .body(Body::empty())
            .unwrap();
        let response = agent.router.clone().oneshot(request).await.unwrap();
        let mut body = response.into_body().into_data_stream();
        let mut text = String::new();
        let deadline = tokio::time::sleep(Duration::from_millis(300));
        tokio::pin!(deadline);
        loop {
            tokio::select! {
                chunk = body.next() => match chunk {
                    Some(Ok(chunk)) => text.push_str(&String::from_utf8_lossy(&chunk)),
                    _ => break,
                },
                () = &mut deadline => break,
            }
        }
        text
    }

    #[tokio::test]
    async fn starts_waits_and_reports() {
        let agent = Agent::new().await;
        let parent = parent(&agent, "hang").await;
        let id = start(&agent, parent, "do the job").await.unwrap();

        let reports = wait(&agent, parent, &[id], 10).await;
        assert_eq!(reports, [("done".to_owned(), json!("done"))]);

        // An ordinary session of the user's, next to its parent, with the call that started it.
        let list = sessions(&agent).await;
        let find = |id: i64| list.iter().find(|s| s["id"] == id).unwrap().clone();
        let (subagent, parent_session) = (find(id), find(parent));
        assert_eq!(subagent["parent_id"], parent);
        assert_eq!(subagent["parent_call"], "call-agents");
        assert_eq!(subagent["folder_id"], parent_session["folder_id"]);
        assert_eq!(subagent["approvals"], parent_session["approvals"]);
        // How it ended, for its card once the parent's run is over.
        assert_eq!(subagent["last_end"], "end_turn");
        assert!(subagent["last_end_at"].as_str().is_some_and(|at| at >= subagent["created_at"].as_str().unwrap()));
        assert_eq!(parent_session["parent_id"], Value::Null);
        let messages = agent.messages(id).await;
        assert_eq!(messages[0]["content"][0]["text"], "do the job");

        // The parent's page hears how its subagent went.
        let events = events(&agent, parent).await;
        assert!(events.contains("event: subagent"), "{events}");
        assert!(events.contains(&format!(r#""id":{id}"#)), "{events}");
        assert!(events.contains(r#""status":"done""#), "{events}");

        // A long report is cut, saying where the rest is.
        let id = start(&agent, parent, "long report").await.unwrap();
        let reports = wait(&agent, parent, &[id], 10).await;
        let report = reports[0].1.as_str().unwrap();
        assert!(report.len() < 20_200, "{}", report.len());
        assert!(report.ends_with("sessions_read has the whole of it]"));

        agent
            .call("POST", &format!("/sessions/{parent}/stop"), Some(1), None)
            .await;
    }

    #[tokio::test]
    async fn checks_the_model() {
        let agent = Agent::new().await;
        let parent = parent(&agent, "hang").await;
        let input = json!({ "title": "job", "prompt": "x", "model": "gpt-9" });
        let err = tool(&agent, parent, "start", input).await.unwrap_err();
        assert!(err.contains("fake-1, fake-2"), "{err}");
        let input = json!({ "title": "job", "prompt": "x", "model": "fake-1", "effort": "max" });
        let err = tool(&agent, parent, "start", input).await.unwrap_err();
        assert!(err.contains("takes no effort"), "{err}");
        // By name too.
        let input = json!({ "title": "job", "prompt": "x", "model": "Fake 2" });
        let started = tool(&agent, parent, "start", input).await.unwrap();
        assert_eq!(started["model"], "fake-2");
        agent
            .call("POST", &format!("/sessions/{parent}/stop"), Some(1), None)
            .await;
    }

    #[tokio::test]
    async fn subagents_run_side_by_side() {
        let agent = Agent::new().await;
        let parent = parent(&agent, "hang").await;
        let began = Instant::now();
        let a = start(&agent, parent, "sleep 700").await.unwrap();
        let b = start(&agent, parent, "sleep 500").await.unwrap();
        let reports = wait(&agent, parent, &[a, b], 10).await;
        let took = began.elapsed();
        assert_eq!(reports[0], ("done".to_owned(), json!("slept")));
        assert_eq!(reports[1], ("done".to_owned(), json!("slept")));
        assert!(took >= Duration::from_millis(700), "{took:?}");
        assert!(
            took < Duration::from_millis(1150),
            "one after the other: {took:?}"
        );

        // A short wait gives up with them still running.
        let c = start(&agent, parent, "hang").await.unwrap();
        let began = Instant::now();
        let reports = wait(&agent, parent, &[c], 1).await;
        assert!(began.elapsed() >= Duration::from_millis(900));
        assert_eq!(reports, [("running".to_owned(), Value::Null)]);
        agent
            .call("POST", &format!("/sessions/{parent}/stop"), Some(1), None)
            .await;
    }

    #[tokio::test]
    async fn keeps_to_the_limits() {
        let agent = Agent::new().await;
        let (code, settings) = agent.call("GET", "/settings", Some(1), None).await;
        assert_eq!(code, StatusCode::OK);
        assert_eq!(
            settings,
            json!({
                "max_subagents_per_session": 3,
                "max_subagents": 6,
                "temporary_session_days": 3,
                "default_model": null,
                "voice_model": null,
                "speech_to_text": null,
                "work_in_branches": false
            })
        );
        for bad in [
            json!({ "max_subagents": 0 }),
            json!({ "max_subagents_per_session": "2" }),
            json!({ "max_subagents": 1.5 }),
            json!({ "max_agents": 2 }),
            json!([]),
        ] {
            let (code, _) = agent
                .call("PATCH", "/settings", Some(1), Some(bad.clone()))
                .await;
            assert_eq!(code, StatusCode::BAD_REQUEST, "{bad}");
        }
        let (code, _) = agent.call("GET", "/settings", None, None).await;
        assert_eq!(code, StatusCode::UNAUTHORIZED);

        let limits = json!({ "max_subagents_per_session": 2, "max_subagents": 3 });
        let (code, settings) = agent
            .call("PATCH", "/settings", Some(1), Some(limits.clone()))
            .await;
        assert_eq!(code, StatusCode::OK);
        assert_eq!(
            settings,
            json!({
                "max_subagents_per_session": 2,
                "max_subagents": 3,
                "temporary_session_days": 3,
                "default_model": null,
                "voice_model": null,
                "speech_to_text": null,
                "work_in_branches": false
            })
        );

        let first = parent(&agent, "hang").await;
        start(&agent, first, "hang").await.unwrap();
        let done = start(&agent, first, "end").await.unwrap();
        wait(&agent, first, &[done], 10).await;
        // A finished one leaves its place.
        start(&agent, first, "hang").await.unwrap();
        let err = start(&agent, first, "hang").await.unwrap_err();
        assert!(err.contains("max_subagents_per_session"), "{err}");
        assert!(err.contains("wait for one to finish"), "{err}");

        let second = parent(&agent, "hang").await;
        start(&agent, second, "hang").await.unwrap();
        let err = start(&agent, second, "hang").await.unwrap_err();
        assert!(err.contains("max_subagents "), "{err}");
        assert!(err.contains("in all sessions"), "{err}");

        // Only what's asked for changes.
        let (_, settings) = agent
            .call(
                "PATCH",
                "/settings",
                Some(1),
                Some(json!({ "max_subagents": 10 })),
            )
            .await;
        assert_eq!(
            settings,
            json!({
                "max_subagents_per_session": 2,
                "max_subagents": 10,
                "temporary_session_days": 3,
                "default_model": null,
                "voice_model": null,
                "speech_to_text": null,
                "work_in_branches": false
            })
        );
        start(&agent, second, "hang").await.unwrap();

        for parent in [first, second] {
            agent
                .call("POST", &format!("/sessions/{parent}/stop"), Some(1), None)
                .await;
        }
    }

    /// A subagent calls tools past an ordinary session's round limit, up to its own.
    #[tokio::test]
    async fn subagents_get_more_rounds() {
        let agent = Agent::new().await;
        let parent = parent(&agent, "hang").await;
        let id = start(&agent, parent, "tools").await.unwrap();
        let waited = tool(&agent, parent, "wait", json!({ "ids": [id], "timeout_s": 60 }))
            .await
            .unwrap();
        let report = &waited["subagents"][0];
        assert_eq!(report["status"], "failed", "{report}");
        assert_eq!(report["error"], "it reached the limit of rounds of tool calls");
        let rounds = agent
            .messages(id)
            .await
            .iter()
            .filter(|message| message["content"][0]["type"] == "tool_use")
            .count();
        assert_eq!(rounds, 300);
        agent
            .call("POST", &format!("/sessions/{parent}/stop"), Some(1), None)
            .await;
    }

    #[tokio::test]
    async fn subagents_cant_start_subagents() {
        let agent = Agent::new().await;
        let parent = parent(&agent, "list tools").await;
        agent.ended(parent).await;
        let tools = agent.messages(parent).await[1]["content"][0]["text"].clone();
        let tools = tools.as_str().unwrap();
        assert!(tools.contains("agents_start"), "{tools}");
        assert!(tools.contains("sessions_read"), "{tools}");

        let id = start(&agent, parent, "list tools").await.unwrap();
        let reports = wait(&agent, parent, &[id], 10).await;
        let tools = reports[0].1.as_str().unwrap();
        assert!(tools.contains("sessions_read"), "{tools}");
        assert!(!tools.contains("agents_"), "{tools}");
    }

    #[tokio::test]
    async fn stopping_the_parent_stops_them() {
        let agent = Agent::new().await;
        let parent_id = parent(&agent, "hang").await;
        let a = start(&agent, parent_id, "hang").await.unwrap();
        let b = start(&agent, parent_id, "hang").await.unwrap();
        let (code, _) = agent
            .call(
                "POST",
                &format!("/sessions/{parent_id}/stop"),
                Some(1),
                None,
            )
            .await;
        assert_eq!(code, StatusCode::NO_CONTENT);
        let reports = wait(&agent, parent_id, &[a, b], 10).await;
        assert_eq!(reports[0].0, "stopped");
        assert_eq!(reports[1].0, "stopped");

        // Stopping a later run stops one that an earlier run started.
        let parent_id = parent(&agent, "sleep 400").await;
        let c = start(&agent, parent_id, "hang").await.unwrap();
        agent.ended(parent_id).await;
        assert_eq!(agent.send(parent_id, "hang").await, StatusCode::ACCEPTED);
        assert_eq!(wait(&agent, parent_id, &[c], 0).await[0].0, "running");
        let path = format!("/sessions/{parent_id}/stop");
        let (code, _) = agent.call("POST", &path, Some(1), None).await;
        assert_eq!(code, StatusCode::NO_CONTENT);
        assert_eq!(wait(&agent, parent_id, &[c], 10).await[0].0, "stopped");
    }

    #[tokio::test]
    async fn subagents_go_on_after_the_parents_answer() {
        let agent = Agent::new().await;
        // It finishes, or fails.
        for (text, end) in [("sleep 400", "end_turn"), ("fail", "error")] {
            let parent_id = parent(&agent, text).await;
            let c = start(&agent, parent_id, "sleep 1500").await.unwrap();
            assert_eq!(agent.ended(parent_id).await["last_end"], end);
            assert_eq!(wait(&agent, parent_id, &[c], 0).await[0].0, "running");
            // It still counts.
            assert_eq!(agent.state.runs.running_subagents(Some(parent_id)), 1);
            let reports = wait(&agent, parent_id, &[c], 10).await;
            assert_eq!(reports, [("done".to_owned(), json!("slept"))]);
        }
    }

    #[tokio::test]
    async fn a_later_answer_gets_the_report() {
        let agent = Agent::new().await;
        let parent_id = parent(&agent, "sleep 300").await;
        let between = start(&agent, parent_id, "sleep 600").await.unwrap();
        let during = start(&agent, parent_id, "sleep 2000").await.unwrap();
        agent.ended(parent_id).await;
        // One ends while the parent has no run, the other during a run that didn't start it.
        agent.ended(between).await;
        assert_eq!(agent.send(parent_id, "hang").await, StatusCode::ACCEPTED);
        let reports = wait(&agent, parent_id, &[between, during], 10).await;
        let done = ("done".to_owned(), json!("slept"));
        assert_eq!(reports, [done.clone(), done]);
        // That run's page hears of the one that ended during it.
        let events = events(&agent, parent_id).await;
        assert!(events.contains(&format!(r#""id":{during}"#)), "{events}");
        assert!(events.contains(r#""status":"done""#), "{events}");
        agent.state.runs.stop(parent_id);
    }

    /// As the kanban does when a step has reported, while the step's session still answers.
    #[tokio::test]
    async fn a_package_ends_the_subagents_but_not_the_answer() {
        let agent = Agent::new().await;
        let parent_id = parent(&agent, "sleep 1500").await;
        let a = start(&agent, parent_id, "hang").await.unwrap();
        let path = format!("/automations/sessions/{parent_id}/subagents/stop");
        let end = async |user: i64| {
            agent.call("POST", &format!("{path}?user={user}"), None, None).await.0
        };
        assert_eq!(end(2).await, StatusCode::NOT_FOUND);
        assert!(agent.state.runs.is_running(a));
        assert_eq!(end(1).await, StatusCode::NO_CONTENT);
        assert!(!agent.state.runs.is_running(a), "answered before it ended");
        assert!(agent.state.runs.is_running(parent_id));
        let err = start(&agent, parent_id, "hang").await.unwrap_err();
        assert!(err.contains("can't start subagents any more"), "{err}");
        assert_eq!(agent.ended(parent_id).await["last_end"], "end_turn");

        // A later answer, e.g. to the user, may start them again. One without a run can be ended too.
        assert_eq!(agent.send(parent_id, "sleep 300").await, StatusCode::ACCEPTED);
        let b = start(&agent, parent_id, "hang").await.unwrap();
        agent.ended(parent_id).await;
        assert_eq!(end(1).await, StatusCode::NO_CONTENT);
        assert_eq!(wait(&agent, parent_id, &[b], 0).await[0].0, "stopped");
    }

    /// Waits until the fake package `tooly` has the session's call of the tool.
    async fn called(session: i64, tool: &str) {
        let session = session.to_string();
        for _ in 0..500 {
            let calls = TOOL_CALLS.lock().unwrap().clone();
            if calls.iter().any(|(name, call)| name == tool && call["session"] == session) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("session {session} didn't call {tool}");
    }

    /// The cancel `tooly` got for the session's call, if it gets one within a second.
    async fn cancelled(session: i64) -> Option<Value> {
        let session = session.to_string();
        for _ in 0..100 {
            let cancels = CANCELLED.lock().unwrap().clone();
            if let Some((_, call)) = cancels.into_iter().find(|(_, call)| call["session"] == session) {
                return Some(call);
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        None
    }

    #[tokio::test]
    async fn stopping_cancels_the_call_it_waited_for() {
        let agent = &Agent::new().await;
        let stop = |id: i64| async move {
            let path = format!("/sessions/{id}/stop");
            let (code, _) = agent.call("POST", &path, Some(1), None).await;
            assert_eq!(code, StatusCode::NO_CONTENT);
        };

        // The session's own call: its package gets it as it got the call, without the approval
        // field.
        let id = parent(agent, "slow tool").await;
        called(id, "slow").await;
        let started = Instant::now();
        stop(id).await;
        agent.ended(id).await;
        assert!(started.elapsed() < Duration::from_secs(1));
        let call = cancelled(id).await.expect("the call wasn't cancelled");
        assert_eq!(call["input"], json!({ "n": 1 }));
        assert_eq!(call["user"], 1);
        let results = &agent.messages(id).await[2]["content"][0];
        assert_eq!(results["is_error"], true);
        assert_eq!(
            results["content"][0]["text"],
            "the user stopped the run before this call finished"
        );

        // A subagent's, when its parent is stopped.
        let parent_id = parent(agent, "hang").await;
        let subagent = start(agent, parent_id, "slow tool").await.unwrap();
        called(subagent, "slow").await;
        stop(parent_id).await;
        assert!(cancelled(subagent).await.is_some());
        assert!(cancelled(parent_id).await.is_none());

        // A package without cancels: the run stops all the same.
        let id = parent(agent, "stuck tool").await;
        called(id, "stuck").await;
        stop(id).await;
        assert_eq!(agent.ended(id).await["last_end"], "stopped");
        assert!(cancelled(id).await.is_none());
    }

    #[tokio::test]
    async fn deleting_the_parent_deletes_them() {
        let agent = Agent::new().await;
        let parent_id = parent(&agent, "hang").await;
        let a = start(&agent, parent_id, "hang").await.unwrap();
        let b = start(&agent, parent_id, "end").await.unwrap();
        agent.ended(b).await;
        // As the kanban deletes an automation's session.
        let path = format!("/automations/sessions/{parent_id}?user=1");
        let (code, _) = agent.call("DELETE", &path, None, None).await;
        assert_eq!(code, StatusCode::NO_CONTENT);
        for id in [a, b] {
            let path = format!("/sessions/{id}/messages");
            assert_eq!(
                agent.call("GET", &path, Some(1), None).await.0,
                StatusCode::NOT_FOUND
            );
        }
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM messages")
            .fetch_one(&agent.db)
            .await
            .unwrap();
        assert_eq!(left, 0);
        for _ in 0..200 {
            if !agent.state.runs.is_running(a) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the deleted subagent goes on running");
    }

    #[tokio::test]
    async fn only_the_parent_may_wait_or_stop() {
        let agent = Agent::new().await;
        let parent_id = parent(&agent, "hang").await;
        let other = parent(&agent, "hang").await;
        let id = start(&agent, parent_id, "hang").await.unwrap();
        for (name, input) in [
            ("wait", json!({ "ids": [id], "timeout_s": 1 })),
            ("stop", json!({ "id": id })),
            // Not a subagent at all.
            ("stop", json!({ "id": other })),
            ("wait", json!({ "ids": [id, other], "timeout_s": 1 })),
        ] {
            let err = tool(&agent, other, name, input).await.unwrap_err();
            assert!(
                err.contains("isn't a subagent this session started"),
                "{err}"
            );
        }
        assert!(agent.state.runs.is_running(id));
        let stopped = tool(&agent, parent_id, "stop", json!({ "id": id }))
            .await
            .unwrap();
        assert_eq!(stopped["stopped"], true);
        assert_eq!(wait(&agent, parent_id, &[id], 10).await[0].0, "stopped");
        for session in [parent_id, other] {
            agent
                .call("POST", &format!("/sessions/{session}/stop"), Some(1), None)
                .await;
        }
    }

    #[tokio::test]
    async fn a_deleted_subagent_doesnt_cost_the_others_reports() {
        let agent = Agent::new().await;
        let parent_id = parent(&agent, "hang").await;
        let a = start(&agent, parent_id, "hang").await.unwrap();
        let b = start(&agent, parent_id, "sleep 400").await.unwrap();
        // Deleted by the user while the parent waits on both.
        let input = json!({ "ids": [a, b], "timeout_s": 10 });
        let delete = async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let path = format!("/sessions/{a}");
            agent.call("DELETE", &path, Some(1), None).await.0
        };
        let began = Instant::now();
        let (waited, deleted) = tokio::join!(tool(&agent, parent_id, "wait", input), delete);
        assert_eq!(deleted, StatusCode::NO_CONTENT);
        assert!(began.elapsed() < Duration::from_secs(5));
        let waited = waited.unwrap();
        let reports = waited["subagents"].as_array().unwrap();
        assert_eq!(reports[0]["id"], a);
        assert_eq!(reports[0]["status"], "deleted");
        let error = reports[0]["error"].as_str().unwrap();
        assert!(error.contains(&format!("session {a} ")), "{error}");
        assert!(error.contains("deleted"), "{error}");
        assert_eq!(reports[1]["id"], b);
        assert_eq!(reports[1]["status"], "done");
        assert_eq!(reports[1]["report"], "slept");

        // Deleted before the wait: the same, and a missing session can't be stopped.
        let reports = wait(&agent, parent_id, &[a, b], 10).await;
        assert_eq!(reports[0], ("deleted".to_owned(), Value::Null));
        assert_eq!(reports[1], ("done".to_owned(), json!("slept")));
        let err = tool(&agent, parent_id, "stop", json!({ "id": a }))
            .await
            .unwrap_err();
        assert!(err.contains("session not found"), "{err}");
        agent
            .call(
                "POST",
                &format!("/sessions/{parent_id}/stop"),
                Some(1),
                None,
            )
            .await;
    }

    #[tokio::test]
    async fn approvals_wait_in_the_subagents_session() {
        let agent = Agent::new().await;
        let parent_id = parent(&agent, "hang").await;
        let id = start(&agent, parent_id, "approve").await.unwrap();
        let mut status = String::new();
        for _ in 0..20 {
            status = wait(&agent, parent_id, &[id], 0).await[0].0.clone();
            if status == "waiting_for_approval" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(status, "waiting_for_approval");
        let waiting = sessions(&agent).await;
        let session = waiting.iter().find(|s| s["id"] == id).unwrap();
        assert_eq!(session["waiting"], true);

        let body = json!({ "call": "call-1", "approve": true });
        let path = format!("/sessions/{id}/approval");
        let (code, _) = agent.call("POST", &path, Some(1), Some(body)).await;
        assert_eq!(code, StatusCode::NO_CONTENT);
        let reports = wait(&agent, parent_id, &[id], 10).await;
        assert_eq!(reports, [("done".to_owned(), json!("approved"))]);
        agent
            .call(
                "POST",
                &format!("/sessions/{parent_id}/stop"),
                Some(1),
                None,
            )
            .await;
    }

    #[test]
    fn describes_the_models_with_their_hints() {
        let model = |id: &str, hint: Option<&str>, efforts: Vec<Effort>| Model {
            id: id.into(),
            name: id.to_uppercase(),
            efforts,
            default_effort: None,
            small: false,
            context_window: None,
            hint: hint.map(Into::into),
            vision: false,
        };
        let providers = [Provider {
            id: "p".into(),
            name: "Provider".into(),
            dev: false,
            auto_models: Vec::new(),
            models: vec![
                model(
                    "big",
                    Some("Strongest; slow."),
                    vec![Effort::Low, Effort::High],
                ),
                model("small", None, vec![]),
            ],
        }];
        let tools = definitions(&providers, false);
        let names: Vec<&str> = tools.iter().map(|tool| tool.name.as_str()).collect();
        assert_eq!(names, ["start", "wait", "stop"]);
        assert!(tools[1].description.contains("deleted"));
        let description = &tools[0].description;
        assert!(
            description.contains("- big (BIG, Provider; efforts: low, high): Strongest; slow."),
            "{description}"
        );
        assert!(
            description.contains("- small (SMALL, Provider)\n")
                || description.ends_with("- small (SMALL, Provider)")
        );
        assert!(description.contains("same files"));
        assert!(description.contains("goes on after your answer ends"));
    }
}
