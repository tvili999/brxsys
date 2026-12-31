//! Sessions that other packages start for a user, such as the kanban's automations or a user's
//! scripts: each is an ordinary session of the user's, in a folder of its own at the top of their
//! tree, so they can open it, follow it and answer it like any other. A package can also write to
//! any of the user's sessions: a message the agent answers, or a note that starts no run (e.g. a
//! script's reminder). The answers give the session's `url` in the shell, e.g. for a notification
//! that opens it.
//!
//! The calls come from a package's backend, which has no user of its own, so the user is named
//! in the call. A package calls with its package token, and the system says which package it is
//! in `X-Brxsys-Source-Pkg`; a package's token is trusted to name the user, as the system has one
//! owner (see `system/backend/src/proxy.rs`). A call that carries a user (a page, or a dev setup
//! calling with a user's API token) may only act as that user. A package's call made for a user
//! (`Brxsys-For-User`) is refused before it gets here (see `brx::refuse_own_calls`).

use axum::{
    Json, Router,
    extract::{FromRequestParts, Path, Query, State},
    http::{StatusCode, request::Parts},
    routing::{get, post},
};
use brxsys_provider_api::Effort;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};

use crate::{
    AppState, attachments,
    error::ApiError,
    folders,
    providers::Provider,
    sessions::{self, ContextSize, ModelChoice, NewSession, Sender},
    settings, system,
    user::User,
};

/// Where a session goes when the call doesn't say.
const DEFAULT_FOLDER: &str = ".automations";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/automations/sessions", post(start))
        .route("/automations/sessions/{id}", get(status).delete(delete))
        .route("/automations/sessions/{id}/stop", post(stop))
        .route("/automations/sessions/{id}/subagents/stop", post(stop_subagents))
        .route("/automations/sessions/{id}/messages", post(send))
}

/// Who calls: a package's backend, or a call with a user (who may only act as themselves).
pub struct Caller {
    user: Option<i64>,
    package: Option<String>,
}

impl<S: Send + Sync> FromRequestParts<S> for Caller {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, ApiError> {
        let header = |name: &str| {
            parts
                .headers
                .get(name)
                .and_then(|value| value.to_str().ok())
                .filter(|value| !value.is_empty())
        };
        let caller = Self {
            user: header("x-brxsys-user").and_then(|id| id.parse().ok()),
            package: header("x-brxsys-source-pkg").map(str::to_owned),
        };
        if caller.user.is_none() && caller.package.is_none() {
            return Err(ApiError::Unauthorized);
        }
        Ok(caller)
    }
}

impl Caller {
    /// The user the call acts as.
    fn acting_as(&self, user: i64) -> Result<User, ApiError> {
        match self.user {
            Some(own) if own != user => Err(ApiError::Forbidden(
                "a call with a user can only act as that user".into(),
            )),
            _ => Ok(User(user)),
        }
    }
}

#[derive(Deserialize)]
struct Start {
    /// The system's id of the user the session is for.
    user: i64,
    title: String,
    /// The first message, as the user's; a note with `reply: false`.
    text: String,
    /// Whether the agent answers the text; else it's only a note for the user (see `send`), and no
    /// run starts.
    #[serde(default = "answer")]
    reply: bool,
    /// One of the providers' models, by its id or its name; the user's last choice when left
    /// out or empty.
    #[serde(default)]
    model: Option<String>,
    /// `normal` or `relaxed`.
    #[serde(default)]
    approvals: Option<String>,
    /// Whether it works in branches (see `runs/side_job.rs`); as the agent's settings say when left out.
    #[serde(default)]
    work_in_branches: Option<bool>,
    /// The folder at the top of the user's tree it goes in, made if it isn't there.
    #[serde(default)]
    folder: Option<String>,
    /// Kept until deleted, like a session the user saved; else temporary, as every new session
    /// is, and deleted after a while without activity.
    #[serde(default)]
    saved: bool,
}

fn answer() -> bool {
    true
}

#[derive(Serialize)]
struct Started {
    id: i64,
    folder_id: i64,
    /// Empty when a session of a note has no model yet: there was none to choose.
    provider: String,
    model: String,
    /// Where the user opens it in the shell, e.g. for a notification.
    url: String,
}

/// Makes a session for the user and sends its first message; the run goes on by itself. 409 when
/// there's no model to answer with. With `reply: false` the text is a note, and no run starts: the
/// session gets the model the user would get, if there's one.
async fn start(
    caller: Caller,
    State(state): State<AppState>,
    Json(body): Json<Start>,
) -> Result<(StatusCode, Json<Started>), ApiError> {
    let user = caller.acting_as(body.user)?;
    let wanted = body.model.as_deref().map(str::trim).unwrap_or_default();
    let providers = state.providers.list().await;
    let default = settings::load(&state.db).await?.default_model;
    let last = sessions::last_model(&state.db, user).await?;
    let model = match choose_model(&providers, wanted, default.as_ref(), &last) {
        Ok(model) => model,
        // A note needs no model; the user chooses one when they answer.
        Err(_) if !body.reply && wanted.is_empty() => ModelChoice::default(),
        Err(err) => return Err(err),
    };
    let folder = folders::top_level(
        &state.db,
        user,
        body.folder.as_deref().unwrap_or(DEFAULT_FOLDER),
    )
    .await?;
    let new = NewSession {
        folder: Some(folder),
        title: &body.title,
        model: model.clone(),
        approvals: body.approvals.as_deref().unwrap_or("normal"),
        work_in_branches: body.work_in_branches,
        saved: body.saved,
    };
    let session = sessions::insert(&state, user, new).await?;
    let text = &body.text;
    let sent = if body.reply {
        let events =
            sessions::start_turn(&state, user, session.id, text, Vec::new(), model.clone(), Sender::Starter)
                .await;
        // The run goes on without anyone following it; its events are just let go.
        events.map(|events| drop(tokio::spawn(events.for_each(|_| async {}))))
    } else {
        let package = caller.package.as_deref().unwrap_or_default();
        sessions::add_note(&state, user, session.id, text, package)
            .await
            .map(drop)
    };
    if let Err(err) = sent {
        // A session that never got its message is of no use to anyone.
        let _ = sessions::remove(&state, user, session.id).await;
        return Err(err);
    }
    tracing::info!(
        session = session.id,
        user = user.0,
        package = caller.package.as_deref().unwrap_or("-"),
        "started a session for a package"
    );
    Ok((
        StatusCode::CREATED,
        Json(Started {
            id: session.id,
            folder_id: folder,
            provider: model.provider.unwrap_or_default(),
            model: model.model.unwrap_or_default(),
            url: system::session_url(session.id),
        }),
    ))
}

/// The model to start with: the one asked for, by id or name (case aside), from whichever
/// provider has it; else the default model in the agent's settings while its provider still has
/// it (with its effort if the model still takes it); else the user's last choice while its
/// provider still has it; else the first provider's first model.
fn choose_model(
    providers: &[Provider],
    wanted: &str,
    default: Option<&ModelChoice>,
    last: &ModelChoice,
) -> Result<ModelChoice, ApiError> {
    let choice = |provider: &Provider, model: &brxsys_provider_api::Model, effort| ModelChoice {
        provider: Some(provider.id.clone()),
        model: Some(model.id.clone()),
        effort,
    };
    if !wanted.is_empty() {
        let found = providers.iter().find_map(|provider| {
            provider
                .models
                .iter()
                .find(|model| {
                    model.id.eq_ignore_ascii_case(wanted) || model.name.eq_ignore_ascii_case(wanted)
                })
                .map(|model| choice(provider, model, None))
        });
        return found.ok_or_else(|| {
            ApiError::Conflict(format!("no model provider has a model called “{wanted}”"))
        });
    }
    let still_there = |kept: &ModelChoice| {
        providers.iter().find_map(|provider| {
            (Some(&provider.id) == kept.provider.as_ref())
                .then(|| {
                    provider
                        .models
                        .iter()
                        .find(|m| Some(&m.id) == kept.model.as_ref())
                })
                .flatten()
                .map(|model| (provider, model))
        })
    };
    let default = default.and_then(|default| {
        let (provider, model) = still_there(default)?;
        let effort = default.effort.clone().filter(|effort| {
            Effort::parse(effort).is_some_and(|effort| model.efforts.contains(&effort))
        });
        Some(choice(provider, model, effort))
    });
    default
        .or_else(|| {
            let (provider, model) = still_there(last)?;
            Some(choice(provider, model, last.effort.clone()))
        })
        .or_else(|| {
            let provider = providers.first()?;
            Some(choice(provider, provider.models.first()?, None))
        })
        .ok_or_else(|| ApiError::Conflict("there's no model provider to answer with".into()))
}

#[derive(Deserialize)]
struct Of {
    user: i64,
}

#[derive(Serialize)]
struct Status {
    id: i64,
    /// Whether a reply is on the way.
    running: bool,
    /// Whether it waits for the user: its run for them to approve a call, or, while none goes on,
    /// its last reply for them to answer a UI in it (see `uis.rs`).
    waiting: bool,
    /// How its last run ended: `round_limit`, `error`, `end_turn` or `stopped`; null while it has
    /// never run, and while a run goes on.
    last_end: Option<String>,
    /// The error's text, for `error`.
    last_error: Option<String>,
    /// How full its context is, as the page shows it.
    context: ContextSize,
}

/// Whether the session is busy, how its last run ended and how full its context is; 404 once it's
/// gone.
async fn status(
    caller: Caller,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(of): Query<Of>,
) -> Result<Json<Status>, ApiError> {
    let user = caller.acting_as(of.user)?;
    sessions::transcript(&state.db, user, id).await?;
    let (running, waiting) = sessions::run_state(&state, id).await?;
    // A run's ending is kept before it's let go, so one that isn't running has it.
    let (last_end, last_error) = if running {
        (None, None)
    } else {
        sessions::last_end(&state.db, id).await?
    };
    let context = sessions::context_size(&state.db, id).await?;
    Ok(Json(Status {
        id,
        running,
        waiting,
        last_end,
        last_error,
        context,
    }))
}

#[derive(Deserialize)]
struct Message {
    /// The system's id of the user whose session it is.
    user: i64,
    #[serde(default)]
    text: String,
    /// Ids of files in the system's file store attached to it, as with the user's own messages.
    #[serde(default)]
    files: Vec<String>,
    /// Whether the agent answers it; else it's a note (text only), and no run starts.
    #[serde(default = "answer")]
    reply: bool,
}

#[derive(Serialize)]
struct Sent {
    /// The session's.
    id: i64,
    /// Where the user opens the session in the shell, e.g. for a notification.
    url: String,
}

/// Sends a message to any of the user's sessions as the user, marked as the calling package's,
/// and starts the run that answers it with the session's model; the run goes on by itself: 202.
/// With `reply: false` it's a note for the user instead, shown as the package's, and no run
/// starts: 201. 409 while a run goes on, also while it waits for an approval.
async fn send(
    caller: Caller,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<Message>,
) -> Result<(StatusCode, Json<Sent>), ApiError> {
    let user = caller.acting_as(body.user)?;
    let sent = Sent {
        id,
        url: system::session_url(id),
    };
    // A call with a user's token (a dev setup) names no package.
    let package = caller.package.as_deref().unwrap_or_default();
    if !body.reply {
        if !body.files.is_empty() {
            return Err(ApiError::BadRequest("a note can't have files".into()));
        }
        sessions::add_note(&state, user, id, &body.text, package).await?;
        tracing::info!(
            session = id,
            user = user.0,
            package = caller.package.as_deref().unwrap_or("-"),
            "a package added a note to a session"
        );
        return Ok((StatusCode::CREATED, Json(sent)));
    }
    sessions::check_message(&body.text, body.files.len())?;
    let model = sessions::model_of(&state.db, user, id).await?;
    if model.provider.is_none() || model.model.is_none() {
        return Err(ApiError::Conflict(
            "the session has no model to answer with".into(),
        ));
    }
    let files = attachments::resolve(state.tools.api(), &body.files).await?;
    let events = sessions::start_turn(&state, user, id, &body.text, files, model, Sender::Package(package))
        .await?;
    tokio::spawn(events.for_each(|_| async {}));
    tracing::info!(
        session = id,
        user = user.0,
        package = caller.package.as_deref().unwrap_or("-"),
        "a package sent a message to a session"
    );
    Ok((StatusCode::ACCEPTED, Json(sent)))
}

/// Stops the session's run, if it has one, and its subagents.
async fn stop(
    caller: Caller,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(of): Query<Of>,
) -> Result<StatusCode, ApiError> {
    let user = caller.acting_as(of.user)?;
    sessions::transcript(&state.db, user, id).await?;
    state.runs.stop(id);
    Ok(StatusCode::NO_CONTENT)
}

/// Stops the session's subagents, for a package whose work for the session is over while its run may
/// still be saying so: the run goes on, but can't start any more. Answers once they've ended; 409 when
/// one doesn't in time.
async fn stop_subagents(
    caller: Caller,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(of): Query<Of>,
) -> Result<StatusCode, ApiError> {
    let user = caller.acting_as(of.user)?;
    sessions::ensure_owned(&state.db, user, id).await?;
    if !state.runs.end_subagents(id).await {
        return Err(ApiError::Conflict("a subagent didn't stop in time; try again".into()));
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn delete(
    caller: Caller,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(of): Query<Of>,
) -> Result<StatusCode, ApiError> {
    let user = caller.acting_as(of.user)?;
    sessions::remove(&state, user, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::{
        collections::HashMap,
        sync::{
            Arc, Mutex,
            atomic::{AtomicUsize, Ordering},
        },
        time::Duration,
    };

    use axum::{
        body::{Body, to_bytes},
        http::Request,
        response::IntoResponse,
    };
    use brxsys_provider_api::{
        ContentBlock, Event, MessagesRequest, Model, ModelList, Role, StopReason, Usage,
        sse::encode,
    };
    use futures_util::stream;
    use serde_json::{Value, json};
    use tower::ServiceExt;

    use super::*;
    use crate::{
        providers::Providers, shared::Shared, skills::Skills, system_api::SystemApi, tools::Tools,
    };

    /// A system with one provider, `fake`, whose model answers by the user's last text: `end`
    /// finishes its turn, `fail` fails, `tools` calls a tool every time, and `hang` writes and
    /// never finishes. `count` and `count tools` say what they took (the prompt grows by 1000
    /// tokens a message), the latter calling a tool first; `count` with `fake-2`, a model of no
    /// known window. `dig` counts too, calling a tool every round until the conversation was
    /// compacted. The others say nothing. Asked for a summary, it writes one that ends with the
    /// user's last line, so the conversation goes on with it; for `count, no summary` it fails.
    /// For subagents: `sleep <ms>` answers `slept` after that long, `list tools` names the tools
    /// it has, `approve` calls a tool that asks for approval, then says `approved`, and `long
    /// report` writes 30000 characters. `slow tool` and `stuck tool` call the package `tooly`'s
    /// tools of those names, which never answer (see [`TOOL_CALLS`]); only `slow` takes a cancel
    /// (see [`CANCELLED`]). A line `describe` answers with what the last user message's
    /// blocks are. `edit` writes a file in the shared folder, and `edit badly` fails to edit one,
    /// then they say `edited`; `say <text>` answers the text, and `ui <input>` calls
    /// `ui_create` with that JSON (the package `showy` has UIs, `mute` doesn't list its own);
    /// summarizing `which model`, it says the model it is. Writing the draft of a voice conversation
    /// (see `voice.rs`), it lists the phrases, or fails after the phrase `fail` and never finishes
    /// after `hang`. In a voice conversation, words with `honey` in them aren't for it, unless it's not
    /// told that there may be such. `start <input>, ...` calls `agents_start` with each of those JSON inputs, waits for the
    /// subagents that started, and answers what the last calls gave; `recall` answers the
    /// conversation's first line. `read <name>` reads that file in the shared folder, and answers what it got; `study
    /// <name>` too, but only answers that it `studied` it. Questions about folding (see `runs/fold.rs`)
    /// it answers by the words in what they quote: see [`on_the_side`].
    /// News of the session that end the user's text count without their closing bracket, so the session's
    /// last message can be any of these too. What it's asked in a session or beside one is kept in
    /// [`Asked`]. Its file store has two files, [`DOCX`] and [`PNG`].
    /// The speech-to-text provider `hears` says how much audio it got (see [`fake_listen`]); `deaf`
    /// doesn't answer. The text-to-speech provider `speaks` answers with who says what, but for its
    /// voice `gone`; `mute` doesn't answer.
    pub(crate) async fn fake_system() -> String {
        fake_system_keeping(Asked::default()).await
    }

    /// The same, with what its provider is asked kept in `asked`.
    async fn fake_system_keeping(asked: Asked) -> String {
        let fake = Router::new()
            .route(
                "/api/files/{id}/meta",
                get(|Path(id): Path<String>| async move {
                    match fake_file(&id) {
                        Some((filename, content_type, bytes)) => Json(json!({
                            "id": id, "filename": filename, "content_type": content_type,
                            "size": bytes.len(), "created_at": "2026-12-03T00:00:00Z",
                            "url": format!("/api/files/{id}"),
                        }))
                        .into_response(),
                        None => StatusCode::NOT_FOUND.into_response(),
                    }
                }),
            )
            .route(
                "/api/files/{id}",
                get(|Path(id): Path<String>| async move {
                    match fake_file(&id) {
                        Some((_, _, bytes)) => bytes.into_response(),
                        None => StatusCode::NOT_FOUND.into_response(),
                    }
                }),
            )
            .route(
                "/api/packages",
                get(|Query(query): Query<HashMap<String, String>>| async move {
                    let label = &query["label"];
                    Json(if label.starts_with("brxsys.ai-provider=") {
                        json!([{ "name": "fake", "kind": "package" }])
                    } else if label.starts_with("brxsys.ai-tools=") {
                        json!([{ "name": "tooly", "kind": "package" }])
                    } else if label.starts_with("brxsys.ai-ui=") {
                        json!([
                            { "name": "showy", "kind": "package" },
                            { "name": "mute", "kind": "package" },
                        ])
                    } else if label.starts_with("brxsys.stt-provider=") {
                        json!([
                            { "name": "hears", "kind": "package" },
                            { "name": "deaf", "kind": "package" },
                        ])
                    } else if label.starts_with("brxsys.tts-provider=") {
                        json!([
                            { "name": "speaks", "kind": "package" },
                            { "name": "mute", "kind": "package" },
                        ])
                    } else {
                        json!([])
                    })
                }),
            )
            .route(
                "/pkg/tooly/ai/v1/tools",
                get(|| async {
                    let tool = |name: &str| {
                        json!({ "name": name, "description": "never ends", "input_schema": {"type": "object"} })
                    };
                    Json(json!([tool("slow"), tool("stuck")]))
                }),
            )
            .route(
                "/pkg/tooly/ai/v1/tools/{name}",
                post(|Path(name): Path<String>, Json(call): Json<Value>| async move {
                    TOOL_CALLS.lock().unwrap().push((name, call));
                    std::future::pending::<()>().await;
                }),
            )
            // Only `slow` can be cancelled: `stuck` answers 404.
            .route(
                "/pkg/tooly/ai/v1/tools/slow/cancel",
                post(|Json(call): Json<Value>| async move {
                    CANCELLED.lock().unwrap().push(("slow".into(), call));
                    StatusCode::NO_CONTENT
                }),
            )
            .route(
                "/pkg/hears/stt/v1/models",
                get(|| async {
                    Json(json!({ "name": "Hears", "models": [{
                        "id": "counts", "name": "Counts", "languages": ["en", "hu"],
                        "interim": false,
                    }, {
                        "id": "knows", "name": "Knows", "languages": ["en", "hu"],
                        "interim": false, "one_voice": true,
                    }] }))
                }),
            )
            .route("/pkg/hears/stt/v1/listen", get(fake_listen))
            .route(
                "/pkg/speaks/tts/v1/voices",
                get(|| async {
                    Json(json!({ "name": "Speaks", "voices": [
                        { "id": "anna", "name": "Anna", "languages": ["hu"] },
                        { "id": "amy", "name": "Amy", "languages": ["en"] },
                    ] }))
                }),
            )
            .route(
                "/pkg/speaks/tts/v1/speak",
                post(|headers: axum::http::HeaderMap, Json(request): Json<Value>| async move {
                    let (voice, text) = (&request["voice"], &request["text"]);
                    if headers.get("authorization").is_none_or(|token| token != "Bearer token") {
                        StatusCode::UNAUTHORIZED.into_response()
                    } else if voice == "gone" {
                        let error = Json(json!({ "error": "unknown voice" }));
                        (StatusCode::NOT_FOUND, error).into_response()
                    } else {
                        format!("{voice} says {text}").into_response()
                    }
                }),
            )
            .route(
                "/pkg/showy/ai/v1/ui",
                get(|| async {
                    Json(json!([
                        {
                            "name": "value", "description": "Shows a value", "path": "/ui/value",
                            "params": { "type": "object" }, "display": ["inline"],
                        },
                        {
                            "name": "form", "description": "Asks something", "path": "/ui/form",
                            "params": {
                                "type": "object",
                                "properties": { "question": { "type": "string" } },
                                "required": ["question"],
                            },
                            "display": ["block"], "answers": true,
                        },
                        {
                            "name": "away", "description": "", "path": "/../fake/",
                            "params": {}, "display": ["block"],
                        },
                        {
                            "name": "hidden", "description": "", "path": "/",
                            "params": {}, "display": ["popup"],
                        },
                    ]))
                }),
            )
            // Only `value` has a check: `form` answers 404.
            .route(
                "/pkg/showy/ai/v1/ui/value/check",
                post(|Json(check): Json<Value>| async move {
                    match check["params"]["name"].as_str() {
                        Some("there?") if check["unattended"] == true => (
                            StatusCode::FORBIDDEN,
                            Json(json!({ "error": "nobody is there" })),
                        )
                            .into_response(),
                        Some("gone") => (
                            StatusCode::BAD_REQUEST,
                            Json(json!({ "error": "no value gone" })),
                        )
                            .into_response(),
                        Some("broken") => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
                        _ => StatusCode::NO_CONTENT.into_response(),
                    }
                }),
            )
            // As with the check, only `value` prepares.
            .route(
                "/pkg/showy/ai/v1/ui/value/prepare",
                post(|Json(check): Json<Value>| async move {
                    match check["params"]["name"].as_str().unwrap_or_default() {
                        "unready" => {
                            let error = Json(json!({ "error": "not now" }));
                            (StatusCode::BAD_REQUEST, error).into_response()
                        }
                        "wordy" => Json(json!({ "reference": "x".repeat(501) })).into_response(),
                        name => {
                            let reference = format!("{name} for user {}", check["user"]);
                            Json(json!({ "reference": reference })).into_response()
                        }
                    }
                }),
            )
            .route(
                "/pkg/fake/ai/v1/models",
                get(|| async {
                    Json(ModelList {
                        name: "Fake".into(),
                        models: vec![
                            Model {
                                id: "fake-1".into(),
                                name: "Fake 1".into(),
                                efforts: vec![],
                                default_effort: None,
                                small: false,
                                context_window: Some(10_000),
                                hint: None,
                                vision: false,
                            },
                            Model {
                                id: "fake-2".into(),
                                name: "Fake 2".into(),
                                efforts: vec![],
                                default_effort: None,
                                small: false,
                                context_window: None,
                                hint: None,
                                vision: false,
                            },
                        ],
                    })
                }),
            )
            .route(
                "/pkg/fake/ai/v1/messages",
                post(async move |Json(request): Json<MessagesRequest>| {
                    let said = request
                        .messages
                        .iter()
                        .rev()
                        .filter(|message| message.role == Role::User)
                        .map(|message| message.text())
                        .find(|text| !text.is_empty())
                        .unwrap_or_default();
                    let said = match said.strip_suffix(']') {
                        Some(news) if news.contains("[News of the session: ") => news.to_owned(),
                        _ => said,
                    };
                    if request.session.is_some() || request.branch_of.is_some() {
                        asked.lock().unwrap().push(request.clone());
                    }
                    // What `count` took: a prompt that grows with the conversation, part of it read
                    // from the cache, and a short reply.
                    let usage = Event::Usage(Usage {
                        input: 10,
                        output: 5,
                        cache_read: 1000 * request.messages.len() as u64,
                        cache_write: 100,
                    });
                    let answered_tools = request
                        .messages
                        .last()
                        // Those before a side job's words are its parent's.
                        .filter(|message| message.text().is_empty())
                        .is_some_and(|message| message.tool_results().next().is_some());
                    let summarizing = request
                        .system
                        .as_deref()
                        .is_some_and(|system| system.starts_with("You write the summary"));
                    let compacted = request.messages.first().is_some_and(|message| {
                        message
                            .text()
                            .starts_with("[This conversation was compacted")
                    });
                    let user = said
                        .lines()
                        .rev()
                        .find_map(|line| line.strip_prefix("User: "));
                    let last = said.rsplit('\n').next().unwrap_or_default();
                    let drafting = request
                        .system
                        .as_deref()
                        .is_some_and(|system| system.starts_with("You write the prompt"));
                    if let Some(ms) = last.strip_prefix("sleep ") {
                        let ms = ms.parse().unwrap_or(0);
                        tokio::time::sleep(Duration::from_millis(ms)).await;
                    }
                    if drafting && user.is_some_and(|user| user.starts_with("slowly")) {
                        tokio::time::sleep(Duration::from_millis(400)).await;
                    }
                    let tool_names = || {
                        let names: Vec<&str> = request
                            .tools
                            .iter()
                            .map(|tool| tool.name.as_str())
                            .collect();
                        names.join(" ")
                    };
                    let end = |text: String| {
                        vec![
                            Event::Text { text },
                            Event::Stop {
                                reason: StopReason::EndTurn,
                            },
                        ]
                    };
                    // What the last user message's blocks are, one line each.
                    let described = || {
                        let last = request.messages.last().map(|m| m.content.as_slice());
                        let lines: Vec<String> = last
                            .unwrap_or_default()
                            .iter()
                            .map(|block| match block {
                                ContentBlock::Text { text } => format!("text: {text}"),
                                ContentBlock::Image { media_type, .. } => {
                                    format!("image: {media_type}")
                                }
                                _ => "other".into(),
                            })
                            .collect();
                        lines.join("\n")
                    };
                    let aside = on_the_side(&said).await;
                    let events = match last {
                        _ if aside.is_some() => vec![
                            Event::Text { text: aside.unwrap_or_default() },
                            usage,
                            Event::Stop { reason: StopReason::EndTurn },
                        ],
                        _ if drafting => match user.unwrap_or_default() {
                            "nothing, send it" => end("(none)".into()),
                            "fail" | "fail, then send it" => vec![Event::error("no draft today", false)],
                            "hang" => vec![Event::Text {
                                text: "half a draft".into(),
                            }],
                            _ => {
                                let phrases: Vec<_> =
                                    said.lines().filter_map(|l| l.strip_prefix("User: ")).collect();
                                end(format!("Do: {}", phrases.join(", ")))
                            }
                        },
                        _ if said.lines().any(|line| line == "describe") && !summarizing => {
                            end(described())
                        }
                        _ if last.starts_with("sleep ") && !summarizing => end("slept".into()),
                        "list tools" if !summarizing => end(tool_names()),
                        _ if last.ends_with("send it")
                            && request.tools.iter().any(|tool| tool.name == "send_draft") =>
                        {
                            vec![
                                Event::ToolUse {
                                    id: "send".into(),
                                    name: "send_draft".into(),
                                    input: json!({}),
                                },
                                Event::Stop {
                                    reason: StopReason::ToolUse,
                                },
                            ]
                        }
                        "recall" if !summarizing => {
                            let first = request.messages.first().map(|message| message.text());
                            end(first.unwrap_or_default().lines().next().unwrap_or_default().into())
                        }
                        _ if last.starts_with("start ") && !summarizing => {
                            let mut calls: Vec<(&str, Value)> = Vec::new();
                            let mut gave = String::new();
                            if answered_tools {
                                let results = request.messages.last().unwrap().tool_results();
                                let texts: Vec<String> = results
                                    .flat_map(|(_, content, _)| content)
                                    .filter_map(|block| match block {
                                        ContentBlock::Text { text } => Some(text.clone()),
                                        _ => None,
                                    })
                                    .collect();
                                let ids: Vec<i64> = texts
                                    .iter()
                                    .filter_map(|text| serde_json::from_str::<Value>(text).ok())
                                    .filter_map(|started| started["id"].as_i64())
                                    .collect();
                                gave = texts.join("\n");
                                if !ids.is_empty() {
                                    calls.push(("agents_wait", json!({ "ids": ids, "timeout_s": 10 })));
                                }
                            } else {
                                let inputs = format!("[{}]", &last["start ".len()..]);
                                let inputs: Vec<Value> = serde_json::from_str(&inputs).unwrap();
                                calls.extend(inputs.into_iter().map(|input| ("agents_start", input)));
                            }
                            if calls.is_empty() {
                                end(gave)
                            } else {
                                let calls = calls.into_iter().enumerate().map(|(at, (name, input))| {
                                    Event::ToolUse {
                                        id: format!("call-{}-{at}", request.messages.len()),
                                        name: name.into(),
                                        input,
                                    }
                                });
                                calls.chain([Event::Stop { reason: StopReason::ToolUse }]).collect()
                            }
                        }
                        _ if last.starts_with("study ") && !summarizing && answered_tools => {
                            end(last.replacen("study", "studied", 1))
                        }
                        _ if (last.starts_with("read ") || last.starts_with("study "))
                            && !summarizing
                            && !answered_tools => vec![
                            Event::Text { text: "let me look".into() },
                            Event::ToolUse {
                                id: format!("call-{}", request.messages.len()),
                                name: "shared_read_file".into(),
                                input: json!({ "path": format!("/shared/{}", last.split_once(' ').unwrap().1) }),
                            },
                            Event::Stop { reason: StopReason::ToolUse },
                        ],
                        _ if last.starts_with("read ") && !summarizing => {
                            let results = request.messages.last().map(|m| m.content.clone());
                            end(format!("got {}", json!(results)))
                        }
                        _ if last.contains("honey") && !summarizing => {
                            let mut told = request.system.clone().unwrap_or_default();
                            told.extend(request.messages.iter().map(|message| message.text()));
                            let doubts = told.contains("your whole answer is only [not for me]")
                                && !said.contains("these words are for you");
                            end(if doubts { "[Not for me]" } else { "yes, dear" }.into())
                        }
                        _ if last.starts_with("say ") && !summarizing => {
                            // Another line after each `¶`.
                            end(last["say ".len()..].replace('¶', "\n"))
                        }
                        _ if last.starts_with("ui ") && !summarizing && !answered_tools => vec![
                            Event::ToolUse {
                                id: format!("call-{}", request.messages.len()),
                                name: "ui_create".into(),
                                input: serde_json::from_str(&last["ui ".len()..]).unwrap(),
                            },
                            Event::Stop {
                                reason: StopReason::ToolUse,
                            },
                        ],
                        // Whose session the system prompt says it is.
                        "whose" if !summarizing => end(
                            request
                                .system
                                .as_deref()
                                .unwrap_or_default()
                                .lines()
                                .filter(|line| line.starts_with("You're"))
                                .collect::<Vec<_>>()
                                .join("\n"),
                        ),
                        "long report" if !summarizing => end("x".repeat(30_000)),
                        "approve" if !summarizing && !answered_tools => vec![
                            Event::ToolUse {
                                id: format!("call-{}", request.messages.len()),
                                name: "shared_list".into(),
                                input: json!({ "path": "/shared", "approval": "to see" }),
                            },
                            Event::Stop {
                                reason: StopReason::ToolUse,
                            },
                        ],
                        "approve" if !summarizing => end("approved".into()),
                        "edit" | "edit badly" if !summarizing && !answered_tools => {
                            let (name, input) = match last {
                                "edit" => (
                                    "shared_write_file",
                                    json!({ "path": "/shared/plan.md", "content": "the plan" }),
                                ),
                                _ => (
                                    "shared_edit_file",
                                    json!({
                                        "path": "/shared/none.md", "old_text": "a", "new_text": "b"
                                    }),
                                ),
                            };
                            vec![
                                Event::ToolUse {
                                    id: format!("call-{}", request.messages.len()),
                                    name: name.into(),
                                    input,
                                },
                                Event::Stop {
                                    reason: StopReason::ToolUse,
                                },
                            ]
                        }
                        "edit" | "edit badly" if !summarizing => end("edited".into()),
                        _ if summarizing && user == Some("which model") => {
                            end(format!("summary by {}", request.model))
                        }
                        "slow tool" | "stuck tool" if !summarizing && !answered_tools => vec![
                            Event::ToolUse {
                                id: format!("call-{}", request.messages.len()),
                                name: format!("tooly_{}", last.trim_end_matches(" tool")),
                                input: json!({ "n": 1, "approval": "" }),
                            },
                            Event::Stop {
                                reason: StopReason::ToolUse,
                            },
                        ],
                        _ if summarizing => match user.unwrap_or_default() {
                            "count, no summary" | "dig, no summary" => {
                                if user == Some("dig, no summary") {
                                    FAILED_DIG_SUMMARIES.fetch_add(1, Ordering::SeqCst);
                                }
                                vec![Event::error("no summary today", false)]
                            }
                            last => vec![
                                Event::Text {
                                    text: format!("summary\n{last}"),
                                },
                                Event::Stop {
                                    reason: StopReason::EndTurn,
                                },
                            ],
                        },
                        "dig" | "dig, no summary" if !compacted => vec![
                            Event::ToolUse {
                                id: format!("call-{}", request.messages.len()),
                                name: "no_such_tool".into(),
                                input: json!({}),
                            },
                            usage.clone(),
                            Event::Stop {
                                reason: StopReason::ToolUse,
                            },
                        ],
                        "count tools" if !answered_tools => vec![
                            Event::Text {
                                text: "let me look".into(),
                            },
                            Event::ToolUse {
                                id: format!("call-{}", request.messages.len()),
                                name: "no_such_tool".into(),
                                input: json!({}),
                            },
                            usage.clone(),
                            Event::Stop {
                                reason: StopReason::ToolUse,
                            },
                        ],
                        "count" | "count tools" | "count, no summary" | "dig" => vec![
                            Event::Text {
                                text: "counted".into(),
                            },
                            usage,
                            Event::Stop {
                                reason: StopReason::EndTurn,
                            },
                        ],
                        "fail" => vec![Event::error("the model is overloaded", true)],
                        "tools" => vec![
                            Event::ToolUse {
                                id: format!("call-{}", request.messages.len()),
                                name: "no_such_tool".into(),
                                input: json!({}),
                            },
                            Event::Stop {
                                reason: StopReason::ToolUse,
                            },
                        ],
                        "hang" => vec![Event::Text {
                            text: "thinking it over".into(),
                        }],
                        _ => vec![
                            Event::Text {
                                text: "done".into(),
                            },
                            Event::Stop {
                                reason: StopReason::EndTurn,
                            },
                        ],
                    };
                    let hang = said.ends_with("hang") || (drafting && user == Some("hang"));
                    let events = stream::iter(events)
                        .map(|event| Ok::<_, std::convert::Infallible>(encode(&event)));
                    let body = if hang {
                        Body::from_stream(events.chain(stream::pending()))
                    } else {
                        Body::from_stream(events)
                    };
                    ([("content-type", "text/event-stream")], body)
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, fake).await });
        url
    }

    /// What the fake model answers to a question about folding. The note names the request it's about,
    /// and is never done when that has the word `endless`. A new message goes on with the work when it
    /// has the word `it`; to `perhaps` it can't tell, to `slowly` it doesn't answer. The work began with the
    /// last request that has the word `new`, or the first one.
    async fn on_the_side(prompt: &str) -> Option<String> {
        let (_, asked) = prompt.split_once("[This isn't from the user")?;
        let has = |text: &str, wanted: &str| text.split_whitespace().any(|word| word == wanted);
        if let Some((_, message)) = asked.split_once("<message>") {
            let message = message.split("</message>").next().unwrap_or_default();
            if has(message, "slowly") {
                std::future::pending::<()>().await;
            }
            return Some(match message {
                _ if has(message, "it") => "GOES_ON".into(),
                _ if has(message, "perhaps") => "MOVED_ON, or maybe not".into(),
                _ => "MOVED_ON".into(),
            });
        }
        if asked.contains("answer with only its number") {
            let new = asked.lines().rfind(|line| has(line, "new"));
            return Some(new.map_or("1", |line| line.split('.').next().unwrap()).into());
        }
        let request = asked.split('"').nth(1).unwrap_or_default();
        if has(request, "endless") {
            std::future::pending::<()>().await;
        }
        Some(format!("the note about: {request}"))
    }

    /// What a fake system's provider was asked in sessions and their branches. Each has its own, as
    /// tests that run at the same time ask with the same words, in sessions with the same ids.
    pub(crate) type Asked = Arc<Mutex<Vec<MessagesRequest>>>;

    /// The calls of the fake package `tooly`'s tools, as (tool, the `ToolCall`), and the cancels it
    /// took: of all tests, so find a session's by its id.
    pub(crate) static TOOL_CALLS: std::sync::Mutex<Vec<(String, Value)>> =
        std::sync::Mutex::new(Vec::new());
    pub(crate) static CANCELLED: std::sync::Mutex<Vec<(String, Value)>> =
        std::sync::Mutex::new(Vec::new());

    /// Files the fake system's file store has: a document and a PNG.
    pub(crate) const DOCX: &str = "d0c0d0c0d0c0d0c0d0c0d0c0d0c0d0c0";
    pub(crate) const PNG: &str = "00000000000000000000000000000abc";

    /// A file of the fake store: its name, content type and bytes.
    fn fake_file(id: &str) -> Option<(&'static str, &'static str, Vec<u8>)> {
        use base64::Engine;
        match id {
            DOCX => Some((
                "report.docx",
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
                vec![b'x'; 34 * 1024],
            )),
            PNG => {
                let data = crate::images::tests::png_data(40, 30, false);
                let bytes = base64::engine::general_purpose::STANDARD.decode(data).unwrap();
                Some(("shot.png", "image/png", bytes))
            }
            _ => None,
        }
    }

    /// Listens with any model: it's ready at once, then answers each message of audio with a phrase
    /// about it. `refuses` ends with an error, and `breaks` without one.
    async fn fake_listen(
        headers: axum::http::HeaderMap,
        upgrade: axum::extract::WebSocketUpgrade,
    ) -> axum::response::Response {
        use axum::extract::ws::Message;
        if headers.get("authorization").is_none_or(|token| token != "Bearer token") {
            return StatusCode::UNAUTHORIZED.into_response();
        }
        upgrade.on_upgrade(|mut socket| async move {
            let Some(Ok(Message::Text(start))) = socket.recv().await else {
                return;
            };
            let start: Value = serde_json::from_str(&start).unwrap();
            let model = start["model"].as_str().unwrap();
            if model == "refuses" {
                let message = "there's no model refuses";
                let error = json!({ "type": "error", "code": "unknown_model", "message": message });
                let _ = socket.send(Message::text(error.to_string())).await;
                return;
            }
            let mut ready = json!({ "type": "ready" });
            if let Some(voice) = start["voice"].as_str() {
                ready["one_voice"] = json!(true);
                ready["sample"] = json!(voice.len());
            }
            let _ = socket.send(Message::text(ready.to_string())).await;
            if model == "breaks" {
                return;
            }
            let phrase = |text: String| {
                let phrase = json!({
                    "type": "phrase", "text": text, "start": 0, "end": 1, "took": 1, "last": true,
                });
                Message::text(phrase.to_string())
            };
            while let Some(Ok(message)) = socket.recv().await {
                let text = match message {
                    Message::Binary(audio) => {
                        let language = start["language"].as_str().unwrap();
                        format!("{} bytes for {model} in {language}", audio.len())
                    }
                    Message::Text(text) if text.contains("expect") => "expects".into(),
                    _ => "the last".into(),
                };
                let last = text == "the last";
                let _ = socket.send(phrase(text)).await;
                if last {
                    return;
                }
            }
        })
    }

    pub(crate) struct Agent {
        pub(crate) router: Router,
        pub(crate) db: sqlx::SqlitePool,
        pub(crate) state: AppState,
        pub(crate) asked: Asked,
        _dir: tempfile::TempDir,
    }

    impl Agent {
        /// The shared folder.
        pub(crate) fn shared(&self) -> std::path::PathBuf {
            self._dir.path().join("shared")
        }

        pub(crate) async fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let db = crate::db::open(&dir.path().join("state.db")).await.unwrap();
            let asked = Asked::default();
            let api = SystemApi::at(&fake_system_keeping(Arc::clone(&asked)).await, "token");
            let providers = Providers::new(api.clone(), db.clone());
            // There, for the tools that write in it.
            std::fs::create_dir(dir.path().join("shared")).unwrap();
            let shared = Shared::new(dir.path().join("shared"));
            let skills = Skills::new(shared.clone());
            let state = AppState {
                db: db.clone(),
                providers: providers.clone(),
                tools: Tools::new(db.clone(), api, providers, shared, skills),
                runs: Default::default(),
            };
            Self {
                router: crate::app(state.clone(), None),
                db,
                state,
                asked,
                _dir: dir,
            }
        }

        /// Calls the API as a package's backend, or with the user's headers.
        pub(crate) async fn call(
            &self,
            method: &str,
            path: &str,
            as_user: Option<i64>,
            body: Option<Value>,
        ) -> (StatusCode, Value) {
            let mut request = Request::builder().method(method).uri(format!("/api{path}"));
            request = match as_user {
                Some(user) => request.header("x-brxsys-user", user.to_string()),
                None => request.header("x-brxsys-source-pkg", "dev_kanban"),
            };
            let body = match body {
                Some(body) => {
                    request = request.header("content-type", "application/json");
                    Body::from(body.to_string())
                }
                None => Body::empty(),
            };
            let response = self
                .router
                .clone()
                .oneshot(request.body(body).unwrap())
                .await
                .unwrap();
            let status = response.status();
            let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
            (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
        }

        pub(crate) async fn status(&self, id: i64) -> Value {
            let (code, status) = self
                .call(
                    "GET",
                    &format!("/automations/sessions/{id}?user=1"),
                    None,
                    None,
                )
                .await;
            assert_eq!(code, StatusCode::OK, "{status}");
            status
        }

        /// The status once the session's run is over; runs into the round limit take a few
        /// seconds, so it waits up to 20.
        pub(crate) async fn ended(&self, id: i64) -> Value {
            for _ in 0..2000 {
                let status = self.status(id).await;
                if status["running"] == false {
                    return status;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            panic!("the run of session {id} didn't end");
        }

        pub(crate) async fn messages(&self, id: i64) -> Vec<Value> {
            let path = format!("/sessions/{id}/messages");
            let (code, messages) = self.call("GET", &path, Some(1), None).await;
            assert_eq!(code, StatusCode::OK, "{messages}");
            messages.as_array().unwrap().clone()
        }

        pub(crate) async fn send(&self, id: i64, text: &str) -> StatusCode {
            let body = json!({ "user": 1, "text": text });
            let path = format!("/automations/sessions/{id}/messages");
            self.call("POST", &path, None, Some(body)).await.0
        }
    }

    fn ending(status: &Value) -> (Option<&str>, Option<&str>) {
        (status["last_end"].as_str(), status["last_error"].as_str())
    }

    /// The status says how the last run ended, in each of the four ways, and a package's messages
    /// start runs that answer them.
    #[tokio::test]
    async fn says_why_a_run_ended() {
        let agent = Agent::new().await;

        // Never run.
        let (code, made) = agent
            .call(
                "POST",
                "/sessions",
                Some(1),
                Some(json!({ "title": "idle" })),
            )
            .await;
        assert_eq!(code, StatusCode::CREATED);
        let idle = agent.status(made["id"].as_i64().unwrap()).await;
        assert_eq!(ending(&idle), (None, None));

        let start = json!({ "user": 1, "title": "step", "text": "end", "model": "Fake 1" });
        let (code, started) = agent
            .call("POST", "/automations/sessions", None, Some(start))
            .await;
        assert_eq!(code, StatusCode::CREATED, "{started}");
        let id = started["id"].as_i64().unwrap();
        assert_eq!(ending(&agent.ended(id).await), (Some("end_turn"), None));

        assert_eq!(agent.send(id, "fail").await, StatusCode::ACCEPTED);
        let failed = agent.ended(id).await;
        assert_eq!(
            ending(&failed),
            (Some("error"), Some("the model is overloaded"))
        );

        assert_eq!(agent.send(id, "tools").await, StatusCode::ACCEPTED);
        assert_eq!(ending(&agent.ended(id).await), (Some("round_limit"), None));
        // An ordinary session gets 200 rounds; nothing before called tools.
        let rounds = agent
            .messages(id)
            .await
            .iter()
            .filter(|message| message["content"][0]["type"] == "tool_use")
            .count();
        assert_eq!(rounds, 200);

        assert_eq!(agent.send(id, "hang").await, StatusCode::ACCEPTED);
        let running = agent.status(id).await;
        assert_eq!(running["running"], true);
        assert_eq!(ending(&running), (None, None), "no ending while it runs");
        assert_eq!(agent.send(id, "end").await, StatusCode::CONFLICT);
        let path = format!("/automations/sessions/{id}/stop?user=1");
        assert_eq!(
            agent.call("POST", &path, None, None).await.0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(ending(&agent.ended(id).await), (Some("stopped"), None));

        // Stopped from the page.
        assert_eq!(agent.send(id, "hang").await, StatusCode::ACCEPTED);
        let path = format!("/sessions/{id}/stop");
        assert_eq!(
            agent.call("POST", &path, Some(1), None).await.0,
            StatusCode::NO_CONTENT
        );
        assert_eq!(ending(&agent.ended(id).await), (Some("stopped"), None));

        // And back to a finished turn, the error gone.
        assert_eq!(agent.send(id, "end").await, StatusCode::ACCEPTED);
        assert_eq!(ending(&agent.ended(id).await), (Some("end_turn"), None));

        // The package's messages are marked as its own; the first one was the user's.
        let (_, messages) = agent
            .call("GET", &format!("/sessions/{id}/messages"), Some(1), None)
            .await;
        let texts: Vec<(&str, Option<&str>)> = messages
            .as_array()
            .unwrap()
            .iter()
            .filter(|message| message["role"] == "user")
            .flat_map(|message| message["content"].as_array().unwrap())
            .filter(|block| block["type"] == "text")
            .map(|block| (block["text"].as_str().unwrap(), block["watchdog"].as_str()))
            .collect();
        assert_eq!(
            texts,
            [
                ("end", None),
                ("fail", Some("dev_kanban")),
                ("tools", Some("dev_kanban")),
                ("hang", Some("dev_kanban")),
                ("hang", Some("dev_kanban")),
                ("end", Some("dev_kanban")),
            ]
        );
    }

    #[tokio::test]
    async fn messages_only_go_to_the_users_own_sessions() {
        let agent = Agent::new().await;
        let (_, made) = agent
            .call(
                "POST",
                "/sessions",
                Some(1),
                Some(json!({ "title": "no model" })),
            )
            .await;
        let id = made["id"].as_i64().unwrap();
        // Without a model there's nothing to answer with.
        assert_eq!(agent.send(id, "end").await, StatusCode::CONFLICT);
        let model = json!({ "provider": "fake", "model": "fake-1" });
        let path = format!("/sessions/{id}");
        assert_eq!(
            agent.call("PATCH", &path, Some(1), Some(model)).await.0,
            StatusCode::OK
        );

        let path = format!("/automations/sessions/{id}/messages");
        let as_other = json!({ "user": 2, "text": "end" });
        let (code, _) = agent
            .call("POST", &path, None, Some(as_other.clone()))
            .await;
        assert_eq!(code, StatusCode::NOT_FOUND, "another user's session");
        let (code, _) = agent.call("POST", &path, Some(1), Some(as_other)).await;
        assert_eq!(code, StatusCode::FORBIDDEN, "a user acting as another");
        let empty = json!({ "user": 1, "text": "  " });
        let (code, _) = agent.call("POST", &path, None, Some(empty)).await;
        assert_eq!(code, StatusCode::BAD_REQUEST);
        let missing = "/automations/sessions/999/messages";
        let body = json!({ "user": 1, "text": "end" });
        assert_eq!(
            agent.call("POST", missing, None, Some(body)).await.0,
            StatusCode::NOT_FOUND
        );

        // A user's own call (a dev setup) names no package: still marked, with no name. The
        // session is one the user made in the page, not a package's.
        let body = json!({ "user": 1, "text": "end" });
        let (code, sent) = agent.call("POST", &path, Some(1), Some(body)).await;
        assert_eq!(code, StatusCode::ACCEPTED);
        assert_eq!(sent, json!({ "id": id, "url": system::session_url(id) }));
        assert_eq!(ending(&agent.ended(id).await), (Some("end_turn"), None));
        let (_, messages) = agent
            .call("GET", &format!("/sessions/{id}/messages"), Some(1), None)
            .await;
        assert_eq!(messages[0]["content"][0]["watchdog"], "");
    }

    /// A package (e.g. a user's script) can start a session with a note, and add notes to any of
    /// the user's sessions, without a run: the note shows in the messages as the package's, and the
    /// model sees it, introduced as a note, with the next message. The answers say where the user
    /// opens the session.
    #[tokio::test]
    async fn notes_start_no_run() {
        let agent = Agent::new().await;
        let start = json!({
            "user": 1, "title": "reminder", "text": " Water the plants ", "reply": false,
            "folder": "Reminders",
        });
        let (code, started) = agent
            .call("POST", "/automations/sessions", None, Some(start))
            .await;
        assert_eq!(code, StatusCode::CREATED, "{started}");
        let id = started["id"].as_i64().unwrap();
        let url = system::session_url(id);
        assert!(url.starts_with("/pages/") && url.ends_with(&format!("/#{id}")), "{url}");
        assert_eq!(started["url"], url);
        // The model the user would answer with is there, for when they do.
        assert_eq!((&started["provider"], &started["model"]), (&json!("fake"), &json!("fake-1")));
        let status = agent.status(id).await;
        assert_eq!(status["running"], false);
        assert_eq!(ending(&status), (None, None), "never ran");
        let messages = agent.messages(id).await;
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0]["role"], "user");
        assert_eq!(
            messages[0]["content"],
            json!([{ "type": "text", "text": "Water the plants", "note": "dev_kanban" }])
        );

        // Another note, to a session the user made in the page.
        let (_, made) = agent
            .call(
                "POST",
                "/sessions",
                Some(1),
                Some(json!({ "title": "mine", "provider": "fake", "model": "fake-1" })),
            )
            .await;
        let mine = made["id"].as_i64().unwrap();
        let path = format!("/automations/sessions/{mine}/messages");
        let note = json!({ "user": 1, "text": "Reminder from script plants: water them", "reply": false });
        let (code, sent) = agent.call("POST", &path, None, Some(note.clone())).await;
        assert_eq!(code, StatusCode::CREATED, "{sent}");
        assert_eq!(sent, json!({ "id": mine, "url": system::session_url(mine) }));
        assert_eq!(agent.status(mine).await["running"], false);
        assert_eq!(ending(&agent.status(mine).await), (None, None), "never ran");
        let (code, sent) = agent.call("POST", &path, None, Some(note.clone())).await;
        assert_eq!(code, StatusCode::CREATED, "{sent}");
        assert_eq!(agent.messages(mine).await.len(), 2);

        // Not as someone else, not empty, not with files.
        let (code, _) = agent
            .call("POST", &path, None, Some(json!({ "user": 2, "text": "x", "reply": false })))
            .await;
        assert_eq!(code, StatusCode::NOT_FOUND, "another user's session");
        let (code, _) = agent
            .call("POST", &path, Some(2), Some(json!({ "user": 1, "text": "x", "reply": false })))
            .await;
        assert_eq!(code, StatusCode::FORBIDDEN, "a user acting as another");
        let (code, _) = agent
            .call("POST", &path, None, Some(json!({ "user": 1, "text": " ", "reply": false })))
            .await;
        assert_eq!(code, StatusCode::BAD_REQUEST);
        let with_files = json!({ "user": 1, "text": "x", "files": [DOCX], "reply": false });
        let (code, _) = agent.call("POST", &path, None, Some(with_files)).await;
        assert_eq!(code, StatusCode::BAD_REQUEST);
        let missing = json!({ "user": 1, "text": "x", "reply": false });
        let (code, _) = agent
            .call("POST", "/automations/sessions/999/messages", None, Some(missing))
            .await;
        assert_eq!(code, StatusCode::NOT_FOUND);

        // The model sees the notes with the next message, as notes.
        assert_eq!(agent.send(mine, "describe").await, StatusCode::ACCEPTED);
        assert_eq!(ending(&agent.ended(mine).await), (Some("end_turn"), None));
        let messages = agent.messages(mine).await;
        let reply = messages.last().unwrap()["content"][0]["text"].as_str().unwrap();
        let introduced = "text: [A note from the package `dev_kanban`, added to the conversation \
                          for the user without asking you for a reply:]";
        assert_eq!(reply.matches(introduced).count(), 2, "{reply}");
        assert!(reply.contains("Reminder from script plants: water them"), "{reply}");
        assert!(reply.ends_with("text: describe"), "{reply}");
        // Stored as they came, for the page.
        assert_eq!(messages[0]["content"][0]["text"], "Reminder from script plants: water them");

        // Not while a run goes on: it would come between its messages.
        assert_eq!(agent.send(mine, "hang").await, StatusCode::ACCEPTED);
        let (code, _) = agent.call("POST", &path, None, Some(note)).await;
        assert_eq!(code, StatusCode::CONFLICT);
        let stop = format!("/automations/sessions/{mine}/stop?user=1");
        agent.call("POST", &stop, None, None).await;
        agent.ended(mine).await;
    }

    /// A package's call made for a user (`Brxsys-For-User`, as a script could send) is refused:
    /// packages name the user in the body instead.
    #[tokio::test]
    async fn calls_made_for_a_user_are_refused() {
        let agent = Agent::new().await;
        let body = json!({ "user": 1, "title": "t", "text": "end", "model": "Fake 1" });
        let request = Request::builder()
            .method("POST")
            .uri("/api/automations/sessions")
            .header("x-brxsys-user", "1")
            .header("x-brxsys-source-pkg", "scripts")
            .header(crate::brx::MADE_FOR_USER, "1")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let response = agent.router.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        let (_, sessions) = agent.call("GET", "/sessions", Some(1), None).await;
        assert_eq!(sessions, json!([]));
    }

    /// A page that opens the session while a package's message runs sees that message first.
    #[tokio::test]
    async fn a_page_following_a_run_gets_the_message_that_started_it() {
        let agent = Agent::new().await;
        let start = json!({ "user": 1, "title": "step", "text": "end", "model": "Fake 1" });
        let (_, started) = agent
            .call("POST", "/automations/sessions", None, Some(start))
            .await;
        let id = started["id"].as_i64().unwrap();
        agent.ended(id).await;
        assert_eq!(agent.send(id, "hang").await, StatusCode::ACCEPTED);

        let request = Request::builder()
            .uri(format!("/api/sessions/{id}/events"))
            .header("x-brxsys-user", "1")
            .body(Body::empty())
            .unwrap();
        let response = agent.router.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let mut events = response.into_body().into_data_stream();
        let mut seen = String::new();
        // The run hangs after its text, so read until that has come.
        while !seen.contains("thinking it over") {
            let chunk = tokio::time::timeout(Duration::from_secs(5), events.next())
                .await
                .expect("the events go on")
                .expect("the stream doesn't end")
                .unwrap();
            seen.push_str(std::str::from_utf8(&chunk).unwrap());
        }
        let message = seen
            .find("\"watchdog\":\"dev_kanban\"")
            .expect("the message that started the run");
        assert!(message < seen.find("thinking it over").unwrap(), "{seen}");

        let path = format!("/automations/sessions/{id}/stop?user=1");
        agent.call("POST", &path, None, None).await;
        agent.ended(id).await;
    }

    /// Each reply is stored with the tokens its provider said it took, and the session's context
    /// size follows the last one: kept through a failed reply, cleared by a compaction, without a
    /// window for a model whose provider doesn't say.
    #[tokio::test]
    async fn keeps_token_usage_and_context_size() {
        let agent = Agent::new().await;
        let context = |status: &Value| {
            let context = &status["context"];
            (context["used"].clone(), context["window"].clone())
        };
        let start = json!({ "user": 1, "title": "usage", "text": "end", "model": "Fake 1" });
        let (_, started) = agent
            .call("POST", "/automations/sessions", None, Some(start))
            .await;
        let id = started["id"].as_i64().unwrap();
        // A reply that says nothing of its usage leaves it unknown.
        assert_eq!(context(&agent.ended(id).await), (Value::Null, Value::Null));

        // The prompt was 3 messages (end, done, count): 10 + 5 + 3000 + 100.
        assert_eq!(agent.send(id, "count").await, StatusCode::ACCEPTED);
        assert_eq!(context(&agent.ended(id).await), (json!(3115), json!(10_000)));
        // A failed reply sends no usage: the last known stays.
        assert_eq!(agent.send(id, "fail").await, StatusCode::ACCEPTED);
        assert_eq!(context(&agent.ended(id).await), (json!(3115), json!(10_000)));

        // Each round of a run is measured; the last one counts. The failed reply stored nothing, so
        // its message joins the next: 5 messages, then 7 with the call and its results.
        assert_eq!(agent.send(id, "count tools").await, StatusCode::ACCEPTED);
        assert_eq!(context(&agent.ended(id).await), (json!(7115), json!(10_000)));
        let messages = agent.messages(id).await;
        let usage: Vec<_> = messages
            .iter()
            .map(|message| {
                let read = message["usage"]["cache_read"].as_u64();
                (message["role"].as_str().unwrap(), read)
            })
            .collect();
        assert_eq!(
            usage,
            [
                ("user", None),
                ("assistant", None),
                ("user", None),
                ("assistant", Some(3000)),
                ("user", None),
                ("user", None),
                ("assistant", Some(5000)),
                ("user", None),
                ("assistant", Some(7000)),
            ]
        );
        assert_eq!(
            messages[3]["usage"],
            json!({ "input": 10, "output": 5, "cache_read": 3000, "cache_write": 100 })
        );
        assert!(messages[0].get("usage").is_none(), "only replies have usage");

        // The page's list has it, and a page following a run gets it as it changes.
        let (_, sessions) = agent.call("GET", "/sessions", Some(1), None).await;
        assert_eq!(sessions[0]["context"], json!({ "used": 7115, "window": 10_000 }));
        let body = json!({ "text": "count", "provider": "fake", "model": "fake-1" });
        let request = Request::builder()
            .method("POST")
            .uri(format!("/api/sessions/{id}/messages"))
            .header("x-brxsys-user", "1")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let response = agent.router.clone().oneshot(request).await.unwrap();
        let events = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let events = std::str::from_utf8(&events).unwrap();
        let usage = events
            .find("event: usage\ndata: {\"used\":9115,\"window\":10000}")
            .expect(events);
        assert!(events.rfind("event: message").unwrap() < usage, "after the stored reply");

        // A compaction clears it: the model sees less now.
        let compact = json!({ "provider": "fake", "model": "fake-1" });
        let path = format!("/sessions/{id}/compact");
        let (code, _) = agent.call("POST", &path, Some(1), Some(compact)).await;
        assert_eq!(code, StatusCode::OK);
        assert_eq!(context(&agent.ended(id).await), (Value::Null, Value::Null));

        // A model whose provider doesn't say its window: the count without a limit.
        let model = json!({ "provider": "fake", "model": "fake-2" });
        let path = format!("/sessions/{id}");
        agent.call("PATCH", &path, Some(1), Some(model)).await;
        assert_eq!(agent.send(id, "count").await, StatusCode::ACCEPTED);
        let (used, window) = context(&agent.ended(id).await);
        assert!(used.as_i64().unwrap() > 0);
        assert_eq!(window, Value::Null);
    }

    /// A run whose context gets past 80% of the window compacts the session before its next
    /// request and goes on from the summary, between rounds of tool calls too. The session's first
    /// message and the run's new one are kept word for word after the summary. A failed summary is
    /// shown, the run goes on as it was, and the next run tries again.
    #[tokio::test]
    async fn compacts_by_itself_when_the_context_is_nearly_full() {
        let agent = Agent::new().await;
        let used = |status: &Value| status["context"]["used"].as_i64();
        let start = json!({ "user": 1, "title": "long", "text": "dig", "model": "Fake 1" });
        let (_, started) = agent
            .call("POST", "/automations/sessions", None, Some(start))
            .await;
        let id = started["id"].as_i64().unwrap();
        // Rounds of 1, 3, 5, 7 and 9 messages: 9115 of 10000 tokens before the 6th request.
        let status = agent.ended(id).await;
        assert_eq!(ending(&status), (Some("end_turn"), None));
        // The model saw the summary alone: 1000 + 115.
        assert_eq!(used(&status), Some(1115));

        let messages = agent.messages(id).await;
        let kinds: Vec<&str> = messages
            .iter()
            .map(|message| {
                let block = &message["content"][0];
                match (message["role"].as_str().unwrap(), block["type"].as_str().unwrap()) {
                    _ if block["compaction"] == true => "summary",
                    ("assistant", "tool_use") => "call",
                    ("user", "tool_result") => "results",
                    ("user", _) => "user",
                    (_, _) => "reply",
                }
            })
            .collect();
        let rounds = ["call", "results"].repeat(5);
        let expected = [&["user"][..], &rounds, &["summary", "reply"]].concat();
        assert_eq!(kinds, expected);
        let summary = &messages[11]["content"][0];
        assert_eq!(summary["auto"], 91, "how full the context was");
        let text = summary["text"].as_str().unwrap();
        assert!(text.starts_with("[This conversation was compacted automatically"), "{text}");
        assert!(text.ends_with("summary\ndig"), "{text}");
        assert_eq!(messages[12]["content"][0]["text"], "counted");

        // The brief is kept word for word after the summary: the model goes on with it.
        let kept = &messages[11]["content"][1];
        assert_eq!(kept["kept"], "first");
        assert_eq!(kept["text"], "[The conversation's first message, as it was:]\n\ndig");
        assert!(messages[11]["content"].get(2).is_none(), "nothing else kept");

        // Back over 80%: 3, 5, 7, then 9 messages since the summary.
        for text in ["count", "count", "count", "count, no summary"] {
            assert_eq!(agent.send(id, text).await, StatusCode::ACCEPTED);
            agent.ended(id).await;
        }
        assert_eq!(used(&agent.status(id).await), Some(9115));

        // The summary (of the conversation up to `count, no summary`) fails: the page hears of it,
        // and the run answers all the same.
        let body = json!({ "text": "count", "provider": "fake", "model": "fake-1" });
        let request = Request::builder()
            .method("POST")
            .uri(format!("/api/sessions/{id}/messages"))
            .header("x-brxsys-user", "1")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let response = agent.router.clone().oneshot(request).await.unwrap();
        let events = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let events = std::str::from_utf8(&events).unwrap();
        let compacting = events.find("event: compacting").expect(events);
        let failed = events
            .find("event: compacted\ndata: {\"error\":\"the summary failed: no summary today\"}")
            .expect(events);
        let counted = events.find("counted").expect(events);
        assert!(compacting < failed && failed < counted, "{events}");
        assert!(!events.contains("event: error"), "{events}");
        let status = agent.ended(id).await;
        assert_eq!(ending(&status), (Some("end_turn"), None));
        assert_eq!(used(&status), Some(11_115), "nothing compacted");

        // The next run tries again. Its new message isn't summarised, but kept as it is, after the
        // brief: the model answers it.
        assert_eq!(agent.send(id, "please\ncount").await, StatusCode::ACCEPTED);
        let status = agent.ended(id).await;
        assert_eq!(ending(&status), (Some("end_turn"), None));
        assert_eq!(used(&status), Some(1115));
        let messages = agent.messages(id).await;
        let last = &messages[messages.len() - 2]["content"];
        let text = last[0]["text"].as_str().unwrap();
        assert!(text.ends_with("summary\ncount"), "{text}");
        assert!(!text.contains("please"), "{text}");
        assert_eq!(last[1]["text"], "[The conversation's first message, as it was:]\n\ndig");
        assert_eq!(
            last[2]["text"],
            "[A message that came after the summarised conversation, as it was:]\n\nplease\ncount"
        );
        assert_eq!(last[2]["kept"], "new");
        assert!(last.get(3).is_none(), "the finished run's request isn't kept");
        assert_eq!(messages[messages.len() - 1]["content"][0]["text"], "counted");
        let summaries: Vec<_> = messages
            .iter()
            .filter(|message| message["content"][0]["compaction"] == true)
            .map(|message| message["content"][0]["auto"].clone())
            .collect();
        assert_eq!(summaries, [json!(91), json!(111)]);
    }

    /// How many summaries the fake failed for `dig, no summary`.
    static FAILED_DIG_SUMMARIES: AtomicUsize = AtomicUsize::new(0);

    /// A run whose summaries keep failing stops trying after a few, and goes on without.
    #[tokio::test]
    async fn stops_compacting_by_itself_after_a_few_failures() {
        let agent = Agent::new().await;
        let text = "dig, no summary";
        let start = json!({ "user": 1, "title": "long", "text": text, "model": "Fake 1" });
        let (_, started) = agent
            .call("POST", "/automations/sessions", None, Some(start))
            .await;
        let id = started["id"].as_i64().unwrap();
        // It calls tools until the round limit; the context is past 80% from the 6th request on.
        let status = agent.ended(id).await;
        assert_eq!(ending(&status), (Some("round_limit"), None));
        assert_eq!(FAILED_DIG_SUMMARIES.load(Ordering::SeqCst), 3);
    }

    /// A run a restart cut off ended with an error.
    #[tokio::test]
    async fn a_restart_ends_runs_with_an_error() {
        let agent = Agent::new().await;
        let (_, made) = agent
            .call(
                "POST",
                "/sessions",
                Some(1),
                Some(json!({ "title": "cut" })),
            )
            .await;
        let id = made["id"].as_i64().unwrap();
        sessions::record_start(&agent.db, id).await;
        assert_eq!(ending(&agent.status(id).await), (None, None));
        sessions::mark_cut_off(&agent.db).await.unwrap();
        assert_eq!(
            ending(&agent.status(id).await),
            (Some("error"), Some("the agent restarted while it ran"))
        );
    }

    fn provider(id: &str, models: &[&str]) -> Provider {
        Provider {
            id: id.into(),
            name: id.into(),
            dev: false,
            auto_models: Vec::new(),
            models: models
                .iter()
                .map(|m| Model {
                    id: m.to_lowercase(),
                    name: (*m).into(),
                    efforts: match *m {
                        "Deep" => vec![Effort::Low, Effort::High],
                        _ => vec![],
                    },
                    default_effort: None,
                    small: false,
                    context_window: None,
                    hint: None,
                    vision: false,
                })
                .collect(),
        }
    }

    fn picked(choice: ModelChoice) -> (String, String) {
        (choice.provider.unwrap(), choice.model.unwrap())
    }

    #[test]
    fn chooses_a_model() {
        let providers = [provider("a", &["Fast", "Deep"]), provider("b", &["Other"])];
        let none = ModelChoice::default();
        let pair = |p: &str, m: &str| (p.to_owned(), m.to_owned());
        assert_eq!(
            picked(choose_model(&providers, "OTHER", None, &none).unwrap()),
            pair("b", "other")
        );
        assert_eq!(
            picked(choose_model(&providers, "deep", None, &none).unwrap()),
            pair("a", "deep")
        );
        assert!(matches!(
            choose_model(&providers, "missing", None, &none),
            Err(ApiError::Conflict(_))
        ));
        assert_eq!(
            picked(choose_model(&providers, "", None, &none).unwrap()),
            pair("a", "fast")
        );
        let last = ModelChoice {
            provider: Some("b".into()),
            model: Some("other".into()),
            effort: Some("high".into()),
        };
        let chosen = choose_model(&providers, "", None, &last).unwrap();
        assert_eq!(chosen.effort.as_deref(), Some("high"));
        assert_eq!(picked(chosen), pair("b", "other"));
        let gone = ModelChoice {
            provider: Some("c".into()),
            ..last.clone()
        };
        assert_eq!(
            picked(choose_model(&providers, "", None, &gone).unwrap()),
            pair("a", "fast")
        );
        assert!(choose_model(&[], "", None, &none).is_err());

        // The default model comes after one asked for, and before the last one used.
        let default = ModelChoice {
            provider: Some("a".into()),
            model: Some("deep".into()),
            effort: Some("high".into()),
        };
        let chosen = choose_model(&providers, "", Some(&default), &last).unwrap();
        assert_eq!(chosen.effort.as_deref(), Some("high"));
        assert_eq!(picked(chosen), pair("a", "deep"));
        assert_eq!(
            picked(choose_model(&providers, "other", Some(&default), &last).unwrap()),
            pair("b", "other")
        );
        // An effort the model doesn't take (any more) gives way to the model's default.
        let max = ModelChoice {
            effort: Some("max".into()),
            ..default.clone()
        };
        let chosen = choose_model(&providers, "", Some(&max), &none).unwrap();
        assert_eq!(chosen.effort, None);
        assert_eq!(picked(chosen), pair("a", "deep"));
        // A default no provider offers now is skipped.
        let offline = ModelChoice {
            provider: Some("c".into()),
            ..default.clone()
        };
        assert_eq!(
            picked(choose_model(&providers, "", Some(&offline), &last).unwrap()),
            pair("b", "other")
        );
        assert_eq!(
            picked(choose_model(&providers, "", Some(&offline), &none).unwrap()),
            pair("a", "fast")
        );
    }

    /// The default model in the settings: `PATCH /settings` takes only one a provider offers, and
    /// a session a package starts without a model gets it, before the user's last one, while its
    /// provider offers it.
    #[tokio::test]
    async fn sessions_start_with_the_default_model() {
        let agent = Agent::new().await;
        let started_with = |model: Option<&str>| {
            let mut start = json!({ "user": 1, "title": "note", "text": "hi", "reply": false });
            if let Some(model) = model {
                start["model"] = json!(model);
            }
            let agent = &agent;
            async move {
                let (code, started) = agent
                    .call("POST", "/automations/sessions", None, Some(start))
                    .await;
                assert_eq!(code, StatusCode::CREATED, "{started}");
                started["model"].as_str().unwrap().to_owned()
            }
        };
        // The user used fake-1 last.
        agent
            .call(
                "POST",
                "/sessions",
                Some(1),
                Some(json!({ "title": "mine", "provider": "fake", "model": "fake-1" })),
            )
            .await;
        assert_eq!(started_with(None).await, "fake-1");

        for bad in [
            json!({ "default_model": { "provider": "fake", "model": "fake-9", "effort": null } }),
            json!({ "default_model": { "provider": "gone", "model": "fake-2" } }),
            json!({ "default_model": { "provider": "fake", "model": "fake-2", "effort": "high" } }),
            json!({ "default_model": { "provider": "fake" } }),
            json!({ "default_model": { "provider": "fake", "model": "fake-2", "speed": 1 } }),
            json!({ "default_model": "fake-2" }),
            // A bad limit along with a good default changes neither.
            json!({ "default_model": { "provider": "fake", "model": "fake-2" }, "max_subagents": 0 }),
        ] {
            let (code, _) = agent
                .call("PATCH", "/settings", Some(1), Some(bad.clone()))
                .await;
            assert_eq!(code, StatusCode::BAD_REQUEST, "{bad}");
        }
        let (_, settings) = agent.call("GET", "/settings", Some(1), None).await;
        assert_eq!(settings["default_model"], Value::Null);

        let default = json!({ "provider": "fake", "model": "fake-2", "effort": null });
        let (code, settings) = agent
            .call(
                "PATCH",
                "/settings",
                Some(1),
                Some(json!({ "default_model": default })),
            )
            .await;
        assert_eq!(code, StatusCode::OK, "{settings}");
        assert_eq!(settings["default_model"], default);
        assert_eq!(settings["max_subagents"], 6, "the limits stay");
        let (_, settings) = agent.call("GET", "/settings", Some(1), None).await;
        assert_eq!(settings["default_model"], default);
        // Changing a limit keeps the default.
        let (_, settings) = agent
            .call(
                "PATCH",
                "/settings",
                Some(1),
                Some(json!({ "max_subagents": 7 })),
            )
            .await;
        assert_eq!(settings["default_model"], default);

        assert_eq!(started_with(None).await, "fake-2");
        assert_eq!(
            started_with(Some("Fake 1")).await,
            "fake-1",
            "asked for wins"
        );

        // A default no provider offers now is kept, and skipped.
        sqlx::query("UPDATE settings SET default_model = 'fake-0'")
            .execute(&agent.db)
            .await
            .unwrap();
        // The newest session, which asked for fake-1, has the last model used.
        assert_eq!(started_with(None).await, "fake-1");
        let (_, settings) = agent.call("GET", "/settings", Some(1), None).await;
        assert_eq!(settings["default_model"]["model"], "fake-0");

        let (code, settings) = agent
            .call(
                "PATCH",
                "/settings",
                Some(1),
                Some(json!({ "default_model": null })),
            )
            .await;
        assert_eq!(code, StatusCode::OK);
        assert_eq!(settings["default_model"], Value::Null);
        let row: (Option<String>, Option<String>, Option<String>) =
            sqlx::query_as("SELECT default_provider, default_model, default_effort FROM settings")
                .fetch_one(&agent.db)
                .await
                .unwrap();
        assert_eq!(row, (None, None, None));
        assert_eq!(started_with(None).await, "fake-1");
    }

    /// The system prompt names the session and its user, by the name the proxy last gave with the
    /// user's requests, also in runs a package started.
    #[tokio::test]
    async fn the_prompt_names_the_sessions_user() {
        let agent = Agent::new().await;
        let as_user = |user: &str, username: Option<&str>| {
            let mut request = Request::builder()
                .uri("/api/sessions")
                .header("x-brxsys-user", user);
            if let Some(username) = username {
                request = request.header("x-brxsys-username", username);
            }
            let router = agent.router.clone();
            async move {
                let response = router
                    .oneshot(request.body(Body::empty()).unwrap())
                    .await
                    .unwrap();
                assert_eq!(response.status(), StatusCode::OK);
            }
        };
        let whose = async |user: i64| {
            let start = json!({ "user": user, "title": "t", "text": "whose", "model": "Fake 1" });
            let (code, started) = agent
                .call("POST", "/automations/sessions", None, Some(start))
                .await;
            assert_eq!(code, StatusCode::CREATED, "{started}");
            let id = started["id"].as_i64().unwrap();
            let status = format!("/automations/sessions/{id}?user={user}");
            while agent.call("GET", &status, None, None).await.1["running"] != false {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            let path = format!("/sessions/{id}/messages");
            let (_, messages) = agent.call("GET", &path, Some(user), None).await;
            let reply = messages.as_array().unwrap().last().unwrap().clone();
            (id, reply["content"][0]["text"].as_str().unwrap().to_owned())
        };

        // Not known yet: only the session.
        let (id, said) = whose(1).await;
        assert_eq!(said, format!("You're in session {id} of the agent."));

        as_user("1", Some("alice")).await;
        // A request without the name, or another user's, changes nothing.
        as_user("1", None).await;
        as_user("2", Some("bob")).await;
        let (id, said) = whose(1).await;
        assert_eq!(
            said,
            format!(
                "You're working for the user `alice` (their username on the system), in \
                 session {id} of the agent."
            )
        );

        // Renamed.
        as_user("1", Some("alice2")).await;
        let (_, said) = whose(1).await;
        assert!(said.contains("the user `alice2`"), "{said}");
        let (_, said) = whose(2).await;
        assert!(said.contains("the user `bob`"), "{said}");
    }
}
