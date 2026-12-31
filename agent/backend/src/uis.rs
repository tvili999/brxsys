//! UIs of packages in the agent's replies (the UI part of `brxsys-tool-api`). The model makes one
//! with `ui_create`, which finds it among the packages with the `brxsys.ai-ui` label, checks its
//! parameters, tells the package of it and keeps it for the session. The reply shows it with a Markdown link to
//! `brx-ui:<id>`; the page draws it there, in an iframe of its package, or below the reply when the
//! reply never links it. A reference works only in its own session.
//!
//! A UI may take one answer from the user ([`answer`]), which becomes their next message, through
//! the session's queue (see `queue.rs`). Until then the session waits for them, if its last reply
//! shows the UI and they haven't written something else instead ([`wait`], [`stop_waiting`]).

use std::{collections::BTreeSet, sync::LazyLock, time::Duration};

use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, post},
};
use brxsys_tool_api::{
    CHECK, Display, MAX_REFERENCE_BYTES, PREPARE, ToolDefinition, ToolOutput, UI_LABEL, UI_PATH,
    UiCheck, UiDefinition, UiPrepared, VERSION,
};
use regex::Regex;
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{FromRow, SqliteExecutor, SqlitePool};

use crate::{
    AppState,
    error::ApiError,
    queue, sessions,
    skills::valid_name,
    tools::{Caller, Tools},
    user::User,
};

/// What the tools' names start with, as a package's name would.
pub const NAME: &str = "ui";
/// The tool that makes one.
pub const CREATE: &str = "create";
/// The most a UI's parameters may be, as JSON: they're in the conversation, and the page loads
/// every UI's.
const MAX_PARAMS_BYTES: usize = 20_000;
/// The most an answer may be, as JSON: the model reads all of it.
const MAX_ANSWER_BYTES: usize = 10_000;
/// How long a package gets to check parameters, and to answer that it's preparing a UI.
const CHECK_TIMEOUT: Duration = Duration::from_secs(10);
/// How much of each UI's description the error for an unknown one repeats, in characters.
const MAX_LISTED_CHARS: usize = 300;

pub fn definitions() -> Vec<ToolDefinition> {
    vec![ToolDefinition {
        name: CREATE.into(),
        description: "Make a UI of a package to show the user in your reply, e.g. a form. A \
                      package's skill says which UIs it has, and when and how to use them. \
                      Returns a reference, brx-ui:<id>, and how to put it in your reply. The \
                      parameters are stored in the conversation: never put a secret (a password, \
                      a token, a key) in them."
            .into(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "ui": {
                    "type": "string",
                    "description": "The UI, as <package>/<name>.",
                },
                "params": {
                    "type": "object",
                    "description": "Its parameters, as its package describes them: an object, not \
                                    a string of JSON. Never a secret.",
                },
            },
            "required": ["ui"],
            "additionalProperties": false,
        }),
        requires_approval: false,
    }]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateInput {
    ui: String,
    #[serde(default = "no_params")]
    params: Value,
}

fn no_params() -> Value {
    json!({})
}

/// Runs one of the tools, by its name without the prefix. Whatever goes wrong is its error.
pub async fn call(tools: &Tools, caller: &Caller<'_>, name: &str, input: Value) -> ToolOutput {
    let result = match name {
        CREATE => match serde_json::from_value(input) {
            Ok(input) => create(tools, caller, input).await,
            Err(err) => Err(format!("invalid input: {err}")),
        },
        _ => Err(format!("there's no tool {NAME}_{name}")),
    };
    result.map_or_else(ToolOutput::error, ToolOutput::text)
}

async fn create(tools: &Tools, caller: &Caller<'_>, input: CreateInput) -> Result<String, String> {
    let wanted = input.ui.trim();
    let (package, ui) = find(tools, wanted).await?;
    let display = usable(&ui).map_err(|err| format!("{wanted} can't be shown: {err}"))?;
    check_params(&ui.params, &input.params).map_err(|err| format!("{wanted}: {err}"))?;
    let check = UiCheck {
        params: input.params,
        session: caller.session.to_string(),
        user: Some(caller.user),
        unattended: caller.unattended,
    };
    check_with_package(tools, &package, &ui.name, &check).await?;
    let reference = prepare(tools, &package, &ui.name, &check).await?;

    let id: i64 = sqlx::query_scalar(
        "INSERT INTO uis (session_id, call_id, package, name, params, path, display, answers, reference)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(caller.session)
    .bind(caller.call)
    .bind(&package)
    .bind(&ui.name)
    .bind(check.params.to_string())
    .bind(&ui.path)
    .bind(json!(display).to_string())
    .bind(ui.answers)
    .bind(reference)
    .fetch_one(tools.db())
    .await
    .map_err(|err| format!("couldn't keep the UI: {err}"))?;
    Ok(usage(id, &display, ui.answers))
}

/// What the model is told of a UI it made.
fn usage(id: i64, display: &[Display], answers: bool) -> String {
    let place = match (
        display.contains(&Display::Inline),
        display.contains(&Display::Block),
    ) {
        (true, false) => "in the middle of a sentence",
        (false, true) => "alone on its line, with an empty line before and after it",
        _ => {
            "in the middle of a sentence to show it there, or alone on its line, with an empty \
             line before and after it, to show it as a block"
        }
    };
    let mut text = format!(
        "Made brx-ui:{id}. The user doesn't see it yet: put it in your reply as a Markdown link, \
         [a few words saying what it is](brx-ui:{id}), {place}."
    );
    if answers {
        text.push_str(
            " The user's answer comes as their next message: end your turn with that reply, and \
             go on from the answer.",
        );
    }
    text
}

/// The UI `wanted` (`<package>/<name>`) among those of the packages there are now, with its package.
async fn find(tools: &Tools, wanted: &str) -> Result<(String, UiDefinition), String> {
    let lists = tools.listed::<UiDefinition>(UI_LABEL, UI_PATH).await;
    let (package, name) = wanted.split_once('/').unwrap_or((wanted, ""));
    let list = lists.iter().find(|(owner, _)| owner == package);
    if let Some(ui) = list.and_then(|(_, uis)| uis.iter().find(|ui| ui.name == name)) {
        return Ok((package.to_owned(), ui.clone()));
    }
    if list.is_none() {
        // One that has UIs but didn't list them isn't a wrong name.
        let packages = tools.api().packages(UI_LABEL, VERSION).await;
        let packages = packages.map_err(|err| format!("couldn't list the packages: {err}"))?;
        if packages.iter().any(|there| there.name == package) {
            return Err(format!("the package {package} didn't answer with its UIs"));
        }
    }
    let there: Vec<String> = lists
        .iter()
        .flat_map(|(package, uis)| uis.iter().map(move |ui| (package, ui)))
        .map(|(package, ui)| {
            let about: String = ui.description.trim().chars().take(MAX_LISTED_CHARS).collect();
            format!("- {package}/{}: {about}", ui.name)
        })
        .collect();
    Err(if there.is_empty() {
        format!("there's no UI {wanted:?}: no installed package has UIs")
    } else {
        format!("there's no UI {wanted:?}. There are:\n{}", there.join("\n"))
    })
}

/// The ways a UI can be shown that this agent knows, unless its package defined it wrong.
fn usable(ui: &UiDefinition) -> Result<Vec<Display>, String> {
    if !valid_name(&ui.name) {
        return Err("its name isn't lowercase letters, digits and single hyphens".into());
    }
    // It must stay in its package: a browser takes `..`, also as `%2e%2e`, and `\` as `/`.
    let path = ui.path.to_ascii_lowercase().replace("%2e", ".");
    if !path.starts_with('/')
        || path.contains(['\\', '\n', '\r', '\t'])
        || path.split(['/', '?', '#']).any(|part| part == "..")
    {
        return Err(format!("its page's path, {:?}, isn't one in its package", ui.path));
    }
    let display: Vec<_> = [Display::Inline, Display::Block]
        .into_iter()
        .filter(|way| ui.display.contains(way))
        .collect();
    if display.is_empty() {
        return Err("it can be shown neither inline nor as a block".into());
    }
    Ok(display)
}

fn check_params(schema: &Value, params: &Value) -> Result<(), String> {
    if !params.is_object() {
        return Err("`params` must be an object, not e.g. a string of JSON".into());
    }
    if params.to_string().len() > MAX_PARAMS_BYTES {
        return Err(format!("`params` must be at most {MAX_PARAMS_BYTES} bytes as JSON"));
    }
    let validator = jsonschema::validator_for(schema)
        .map_err(|err| format!("its package's schema of the parameters isn't valid: {err}"))?;
    let errors: Vec<String> = validator
        .iter_errors(params)
        .map(|err| match err.instance_path().to_string() {
            path if path.is_empty() => err.to_string(),
            path => format!("{path}: {err}"),
        })
        .collect();
    if errors.is_empty() {
        return Ok(());
    }
    Err(format!(
        "wrong `params`: {}. Their schema: {schema}",
        errors.join("; ")
    ))
}

/// Asks the UI's package whether it takes the parameters; one that doesn't check them does.
async fn check_with_package(
    tools: &Tools,
    package: &str,
    name: &str,
    check: &UiCheck,
) -> Result<(), String> {
    tell_package(tools, package, name, CHECK, check).await?;
    Ok(())
}

/// Tells the UI's package that it's made, and gives back what the package knows it by, if anything.
async fn prepare(
    tools: &Tools,
    package: &str,
    name: &str,
    check: &UiCheck,
) -> Result<Option<String>, String> {
    let Some(response) = tell_package(tools, package, name, PREPARE, check).await? else {
        return Ok(None);
    };
    if response.status() == StatusCode::NO_CONTENT {
        return Ok(None);
    }
    let prepared: UiPrepared = response
        .json()
        .await
        .map_err(|err| format!("couldn't read {package}'s answer when it prepared the UI: {err}"))?;
    match prepared.reference {
        Some(reference) if reference.len() > MAX_REFERENCE_BYTES => Err(format!(
            "{package} gave a reference of over {MAX_REFERENCE_BYTES} bytes for the UI"
        )),
        reference => Ok(reference),
    }
}

/// Posts a UI's parameters to `step` of its package, [`CHECK`] or [`PREPARE`]. `None` when the
/// package doesn't have that step.
async fn tell_package(
    tools: &Tools,
    package: &str,
    name: &str,
    step: &str,
    check: &UiCheck,
) -> Result<Option<reqwest::Response>, String> {
    let api = tools.api();
    let (url, token) = api.system()?;
    let response = api
        .http
        .post(format!("{url}/pkg/{package}{UI_PATH}/{name}/{step}"))
        .timeout(CHECK_TIMEOUT)
        .bearer_auth(token)
        .json(check)
        .send()
        .await
        .map_err(|err| format!("couldn't reach {package}: {err}"))?;
    let status = response.status();
    if status.is_success() {
        return Ok(Some(response));
    }
    // Without the step: no such path, or only pages there, which take no POST.
    if matches!(status, StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED) {
        return Ok(None);
    }
    let body: Value = response.json().await.unwrap_or_default();
    Err(match body["error"].as_str() {
        Some(error) => format!("{package}/{name}: {error}"),
        None => format!("{package} answered {status} when asked to {step} the UI"),
    })
}

/// A UI of a session, as the page gets it.
#[derive(Serialize)]
struct Ui {
    id: i64,
    /// The `ui_create` call that made it.
    call_id: String,
    package: String,
    name: String,
    params: Value,
    /// Its page in the package.
    path: String,
    /// `inline`, `block` or both.
    display: Value,
    /// What its package knows it by.
    reference: Option<String>,
    /// Whether the user answers it.
    answers: bool,
    /// What they answered; `answered_at` says whether they did, as an answer may be `null`.
    answer: Value,
    answered_at: Option<String>,
}

#[derive(FromRow)]
struct UiRow {
    id: i64,
    call_id: String,
    package: String,
    name: String,
    params: String,
    path: String,
    display: String,
    reference: Option<String>,
    answers: bool,
    answer: Option<String>,
    answered_at: Option<String>,
}

impl TryFrom<UiRow> for Ui {
    type Error = ApiError;

    fn try_from(row: UiRow) -> Result<Self, ApiError> {
        let json = |text: &str| serde_json::from_str(text).map_err(ApiError::internal);
        Ok(Self {
            id: row.id,
            call_id: row.call_id,
            package: row.package,
            name: row.name,
            params: json(&row.params)?,
            path: row.path,
            display: json(&row.display)?,
            reference: row.reference,
            answers: row.answers,
            answer: row.answer.as_deref().map_or(Ok(Value::Null), json)?,
            answered_at: row.answered_at,
        })
    }
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/sessions/{id}/uis", get(list))
        .route("/sessions/{id}/uis/{ui}/answer", post(answer))
}

/// The session's UIs, oldest first.
async fn list(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Vec<Ui>>, ApiError> {
    sessions::ensure_owned(&state.db, user, id).await?;
    let rows: Vec<UiRow> = sqlx::query_as(
        "SELECT id, call_id, package, name, params, path, display, reference, answers, answer,
                answered_at
         FROM uis WHERE session_id = ? ORDER BY id",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await?;
    let uis: Result<Vec<Ui>, ApiError> = rows.into_iter().map(Ui::try_from).collect();
    Ok(Json(uis?))
}

#[derive(Deserialize)]
struct Answer {
    result: Value,
}

#[derive(Serialize)]
struct Answered {
    /// The session had no run, so the answer (or what was queued before it) was sent at once: the
    /// page follows that run. Otherwise it waits in the queue.
    sent: bool,
}

/// Keeps the user's answer of a UI and sends it as their message. A UI takes one: 409 for another,
/// e.g. from a second tab.
async fn answer(
    user: User,
    State(state): State<AppState>,
    Path((id, ui)): Path<(i64, i64)>,
    Json(body): Json<Answer>,
) -> Result<Json<Answered>, ApiError> {
    let result = body.result.to_string();
    if result.len() > MAX_ANSWER_BYTES {
        return Err(ApiError::BadRequest(format!(
            "an answer must be at most {MAX_ANSWER_BYTES} bytes as JSON"
        )));
    }
    let mut tx = state.db.begin().await?;
    // Written first, so of two answers at the same time the second finds the first's.
    let answered: Option<String> = sqlx::query_scalar(
        "UPDATE uis SET answer = ?, answered_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), waiting = 0
         WHERE id = ? AND answers AND answered_at IS NULL
           AND session_id = (SELECT id FROM sessions WHERE id = ? AND user_id = ?)
         RETURNING package || '/' || name",
    )
    .bind(&result)
    .bind(ui)
    .bind(id)
    .bind(user.0)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(name) = answered else {
        let answers: Option<bool> = sqlx::query_scalar(
            "SELECT u.answers FROM uis u JOIN sessions s ON s.id = u.session_id
             WHERE u.id = ? AND s.id = ? AND s.user_id = ?",
        )
        .bind(ui)
        .bind(id)
        .bind(user.0)
        .fetch_optional(&mut *tx)
        .await?;
        return Err(match answers {
            None => ApiError::NotFound,
            Some(false) => ApiError::BadRequest("this UI takes no answer".into()),
            Some(true) => ApiError::Conflict("it was answered already".into()),
        });
    };
    let text = format!("[The user answered the UI {name}, brx-ui:{ui}, with:]\n\n{result}");
    queue::add_answer(&mut tx, id, ui, &text).await?;
    tx.commit().await?;
    let sent = queue::send_on(&state, id).await;
    Ok(Json(Answered { sent }))
}

/// The id of the last UI made, in any session: those made later have a higher one.
pub async fn newest(db: &SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT COALESCE(max(id), 0) FROM uis")
        .fetch_one(db)
        .await
        .unwrap_or_else(|err| {
            tracing::error!(?err, "couldn't read the last UI");
            // No UI is newer than this: only those linked in the reply count.
            i64::MAX
        })
}

/// After a finished run: the session waits for the unanswered UIs its reply shows, which are those
/// made in it (after `last`; one it never linked shows below it) and earlier ones it links in
/// `said`. Not being able to is logged, not fatal.
pub async fn wait(db: &SqlitePool, session: i64, last: i64, said: &str) {
    let linked = json!(linked(said)).to_string();
    let result = sqlx::query(
        "UPDATE uis SET waiting = 1
         WHERE session_id = ? AND answers AND answered_at IS NULL
           AND (id > ? OR id IN (SELECT value FROM json_each(?)))",
    )
    .bind(session)
    .bind(last)
    .bind(linked)
    .execute(db)
    .await;
    if let Err(err) = result {
        tracing::error!(?err, session, "couldn't keep that a session waits for an answer");
    }
}

/// The session doesn't wait for its UIs' answers any more; they can still come.
pub async fn stop_waiting<'e>(db: impl SqliteExecutor<'e>, session: i64) -> Result<(), ApiError> {
    sqlx::query("UPDATE uis SET waiting = 0 WHERE session_id = ? AND waiting")
        .bind(session)
        .execute(db)
        .await?;
    Ok(())
}

/// Whether one of the UIs that these calls made still waits for an answer, however old it is.
pub async fn is_open(db: &SqlitePool, session: i64, calls: &[&str]) -> Result<bool, ApiError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM uis
                        WHERE session_id = ? AND call_id IN (SELECT value FROM json_each(?))
                          AND answers AND answered_at IS NULL)",
    )
    .bind(session)
    .bind(json!(calls).to_string())
    .fetch_one(db)
    .await?)
}

/// The UIs that these calls made, a line each for the model: which one, and what the user answered.
pub async fn lines<'e>(
    db: impl SqliteExecutor<'e>,
    session: i64,
    calls: &[&str],
) -> Result<Vec<String>, ApiError> {
    let uis: Vec<(i64, String, String, Option<String>)> = sqlx::query_as(
        "SELECT id, package, name, answer FROM uis
         WHERE session_id = ? AND call_id IN (SELECT value FROM json_each(?)) ORDER BY id",
    )
    .bind(session)
    .bind(json!(calls).to_string())
    .fetch_all(db)
    .await?;
    let line = |(id, package, name, answer): (i64, String, String, Option<String>)| {
        let answer = answer.map(|answer| format!(", answered: {answer}")).unwrap_or_default();
        format!("- brx-ui:{id} ({package}/{name}){answer}")
    };
    Ok(uis.into_iter().map(line).collect())
}

/// Whether the session's last reply has a UI the user hasn't answered.
pub async fn is_waiting(db: &SqlitePool, session: i64) -> Result<bool, ApiError> {
    Ok(
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM uis WHERE session_id = ? AND waiting)")
            .bind(session)
            .fetch_one(db)
            .await?,
    )
}

/// The ids of the UIs a reply's Markdown links, outside code. The page does the same to tell which
/// were never linked (`linkedUis` in `uis.ts`): keep them alike.
fn linked(markdown: &str) -> BTreeSet<i64> {
    static CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new("`[^`\n]+`").unwrap());
    // `[text](brx-ui:1)`, maybe with a title; `[label]: brx-ui:1`; `<brx-ui:1>`.
    static LINK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"\]\(\s*<?brx-ui:(\d+)>?(?:\s[^)\n]*)?\)|\]:\s*<?brx-ui:(\d+)\b|<brx-ui:(\d+)>",
        )
        .unwrap()
    });
    let mut fence: Option<&str> = None;
    let mut text = String::new();
    for line in markdown.lines() {
        let start = line.trim_start();
        let mark = ["```", "~~~"].into_iter().find(|mark| start.starts_with(mark));
        match (fence, mark) {
            (Some(open), Some(mark)) if open == mark => fence = None,
            (Some(_), _) => {}
            (None, Some(mark)) => fence = Some(mark),
            (None, None) => {
                text.push_str(line);
                text.push('\n');
            }
        }
    }
    let text = CODE.replace_all(&text, "");
    LINK.captures_iter(&text)
        .filter_map(|link| link.iter().skip(1).flatten().next()?.as_str().parse().ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;

    use super::*;
    use crate::{automations::tests::Agent, tools::Kit};

    /// A session of user 1's whose first message is `text`, once its run is over.
    async fn session(agent: &Agent, text: &str) -> i64 {
        let start = json!({ "user": 1, "title": "uis", "text": text, "model": "Fake 1" });
        let (code, made) = agent.call("POST", "/automations/sessions", None, Some(start)).await;
        assert_eq!(code, StatusCode::CREATED, "{made}");
        let id = made["id"].as_i64().unwrap();
        agent.ended(id).await;
        id
    }

    async fn uis(agent: &Agent, session: i64) -> Vec<Value> {
        let path = format!("/sessions/{session}/uis");
        let (code, uis) = agent.call("GET", &path, Some(1), None).await;
        assert_eq!(code, StatusCode::OK, "{uis}");
        uis.as_array().unwrap().clone()
    }

    async fn answer(agent: &Agent, session: i64, ui: i64, result: Value) -> (StatusCode, Value) {
        let path = format!("/sessions/{session}/uis/{ui}/answer");
        agent.call("POST", &path, Some(1), Some(json!({ "result": result }))).await
    }

    /// Whether the session waits, in its status and in the list, which must agree.
    async fn waits(agent: &Agent, session: i64) -> bool {
        let waiting = agent.status(session).await["waiting"].as_bool().unwrap();
        let (_, list) = agent.call("GET", "/sessions", Some(1), None).await;
        let listed = list.as_array().unwrap().iter().find(|s| s["id"] == session).unwrap();
        assert_eq!(listed["waiting"], waiting);
        waiting
    }

    /// The result of the last tool call.
    async fn result(agent: &Agent, session: i64) -> (String, bool) {
        let messages = agent.messages(session).await;
        let block = messages
            .iter()
            .rev()
            .map(|message| message["content"][0].clone())
            .find(|block| block["type"] == "tool_result")
            .expect("a tool result");
        let text = block["content"][0]["text"].as_str().unwrap().to_owned();
        (text, block["is_error"] == true)
    }

    #[tokio::test]
    async fn makes_a_ui_for_its_session() {
        let agent = Agent::new().await;
        let id = session(&agent, r#"ui {"ui": "showy/value", "params": {"name": "one"}}"#).await;
        let made = uis(&agent, id).await;
        assert_eq!(made.len(), 1);
        let ui = &made[0];
        assert_eq!((&ui["package"], &ui["name"]), (&json!("showy"), &json!("value")));
        assert_eq!(ui["params"], json!({ "name": "one" }));
        assert_eq!((&ui["path"], &ui["display"]), (&json!("/ui/value"), &json!(["inline"])));
        assert_eq!((&ui["answers"], &ui["answered_at"]), (&json!(false), &Value::Null));
        assert_eq!(ui["reference"], "one for user 1", "what its package gave back");
        let (text, failed) = result(&agent, id).await;
        assert!(!failed && text.contains(&format!("(brx-ui:{})", ui["id"])), "{text}");
        assert!(text.contains("in the middle of a sentence."), "{text}");
        assert!(!waits(&agent, id).await, "it takes no answer");
        let (code, _) = answer(&agent, id, ui["id"].as_i64().unwrap(), json!(1)).await;
        assert_eq!(code, StatusCode::BAD_REQUEST);

        // Another user's session and its UIs aren't there for them.
        let path = format!("/sessions/{id}/uis");
        assert_eq!(agent.call("GET", &path, Some(2), None).await.0, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn says_what_is_wrong() {
        let agent = Agent::new().await;
        for (input, said) in [
            (json!({ "ui": "showy/nope" }), "- showy/form: Asks something"),
            (json!({ "ui": "nope/form" }), "there's no UI \"nope/form\". There are:"),
            (json!({ "ui": "form" }), "there's no UI \"form\""),
            (json!({ "ui": "mute/form" }), "the package mute didn't answer with its UIs"),
            (json!({ "ui": "showy/form" }), "\"question\" is a required property"),
            (json!({ "ui": "showy/form", "params": { "question": 1 } }), "/question: 1 is not"),
            (json!({ "ui": "showy/form", "params": "{}" }), "must be an object"),
            (
                json!({ "ui": "showy/form", "params": { "question": "x".repeat(MAX_PARAMS_BYTES) } }),
                "at most 20000 bytes",
            ),
            (json!({ "ui": "showy/value", "params": { "name": "gone" } }), "showy/value: no value gone"),
            (json!({ "ui": "showy/value", "params": { "name": "broken" } }), "500 Internal Server Error when asked to check"),
            (json!({ "ui": "showy/value", "params": { "name": "unready" } }), "showy/value: not now"),
            (json!({ "ui": "showy/value", "params": { "name": "wordy" } }), "a reference of over 500 bytes"),
            (json!({ "ui": "showy/away" }), "isn't one in its package"),
            (json!({ "ui": "showy/hidden" }), "neither inline nor as a block"),
            (json!({ "ui": "showy/form", "why": "" }), "unknown field"),
        ] {
            let id = session(&agent, &format!("ui {input}")).await;
            let (text, failed) = result(&agent, id).await;
            assert!(failed && text.contains(said), "{input}: {text}");
            assert!(uis(&agent, id).await.is_empty());
        }
    }

    #[tokio::test]
    async fn subagents_dont_get_the_tool() {
        let agent = Agent::new().await;
        let tools = &agent.state.tools;
        let has = |toolset: crate::tools::Toolset| {
            toolset.definitions().iter().any(|tool| tool.name == "ui_create")
        };
        assert!(has(tools.discover(Kit::Session { branches: false, folds: false }).await));
        let subagents = tools.discover(Kit::Subagent).await;
        assert!(!has(subagents));
    }

    /// Its model may call it all the same, as skills tell of it.
    #[tokio::test]
    async fn a_subagent_is_told_why() {
        let agent = Agent::new().await;
        let parent = session(&agent, "end").await;
        let input = r#"ui {"ui": "showy/form", "params": {"question": "Q?"}}"#;
        let id = crate::agents::tests::start(&agent, parent, input).await.unwrap();
        agent.ended(id).await;
        let (text, failed) = result(&agent, id).await;
        assert!(failed && text.contains("a subagent can't show UIs"), "{text}");
        assert!(uis(&agent, id).await.is_empty());
    }

    /// The package hears whether the user is there: they are when they wrote the message, also in a
    /// session that a package started.
    #[tokio::test]
    async fn says_when_nobody_is_there() {
        let agent = Agent::new().await;
        let ui = r#"ui {"ui": "showy/value", "params": {"name": "there?"}}"#;
        let id = session(&agent, ui).await;
        assert_eq!(result(&agent, id).await, ("showy/value: nobody is there".into(), true));
        assert_eq!(agent.status(id).await["last_end"], "end_turn", "it goes on without");

        // From the page.
        let path = format!("/sessions/{id}/messages");
        let message = json!({ "text": ui, "provider": "fake", "model": "fake-1" });
        assert_eq!(agent.call("POST", &path, Some(1), Some(message)).await.0, StatusCode::OK);
        agent.ended(id).await;
        assert_eq!(uis(&agent, id).await.len(), 1);

        // From a package again.
        assert_eq!(agent.send(id, ui).await, StatusCode::ACCEPTED);
        agent.ended(id).await;
        assert_eq!(result(&agent, id).await, ("showy/value: nobody is there".into(), true));
    }

    /// The session waits until the user answers, once; the answer is their message, which the model
    /// reads as text.
    #[tokio::test]
    async fn waits_for_one_answer() {
        let agent = Agent::new().await;
        // The reply doesn't link it: it's shown below it, so it's waited for all the same.
        let id = session(&agent, r#"ui {"ui": "showy/form", "params": {"question": "Q?"}}"#).await;
        assert!(waits(&agent, id).await);
        assert_eq!(uis(&agent, id).await[0]["reference"], Value::Null, "it has no prepare");
        let ui = uis(&agent, id).await[0]["id"].as_i64().unwrap();
        // A note isn't the user's, and a compaction says nothing: it still waits.
        let note = json!({ "user": 1, "text": "note", "reply": false });
        let path = format!("/automations/sessions/{id}/messages");
        assert_eq!(agent.call("POST", &path, None, Some(note)).await.0, StatusCode::CREATED);
        assert!(waits(&agent, id).await);

        let other = session(&agent, "end").await;
        assert_eq!(answer(&agent, other, ui, json!(1)).await.0, StatusCode::NOT_FOUND);
        let path = format!("/sessions/{id}/uis/{ui}/answer");
        let body = json!({ "result": 1 });
        assert_eq!(agent.call("POST", &path, Some(2), Some(body)).await.0, StatusCode::NOT_FOUND);
        let long = json!("x".repeat(MAX_ANSWER_BYTES));
        assert_eq!(answer(&agent, id, ui, long).await.0, StatusCode::BAD_REQUEST);
        assert!(waits(&agent, id).await);

        // Two at the same time: one is taken.
        let (a, b) = tokio::join!(
            answer(&agent, id, ui, json!({ "text": "yes" })),
            answer(&agent, id, ui, json!({ "text": "yes" })),
        );
        let mut codes = [a.0, b.0];
        codes.sort();
        assert_eq!(codes, [StatusCode::OK, StatusCode::CONFLICT]);
        agent.ended(id).await;
        assert!(!waits(&agent, id).await);
        assert_eq!(answer(&agent, id, ui, json!("no")).await.0, StatusCode::CONFLICT);

        let kept = &uis(&agent, id).await[0];
        assert_eq!(kept["answer"], json!({ "text": "yes" }));
        assert!(kept["answered_at"].is_string());
        let messages = agent.messages(id).await;
        let answers: Vec<_> = messages
            .iter()
            .flat_map(|message| message["content"].as_array().unwrap())
            .filter(|block| !block["ui_answer"].is_null())
            .collect();
        assert_eq!(answers.len(), 1);
        assert_eq!(answers[0]["ui_answer"], json!({ "id": ui, "ui": "showy/form" }));
        assert_eq!(
            answers[0]["text"],
            format!("[The user answered the UI showy/form, brx-ui:{ui}, with:]\n\n{{\"text\":\"yes\"}}")
        );
        assert_eq!(messages.last().unwrap()["role"], "assistant", "it was answered");
    }

    /// Writing something else ends the waiting; the UI can be answered later, also while a run goes
    /// on, when the answer waits in the queue and can't be removed. A reply that links the UI again
    /// waits for it again.
    #[tokio::test]
    async fn the_user_may_write_instead() {
        let agent = Agent::new().await;
        let id = session(&agent, r#"ui {"ui": "showy/form", "params": {"question": "Q?"}}"#).await;
        let ui = uis(&agent, id).await[0]["id"].as_i64().unwrap();
        assert_eq!(agent.send(id, "end").await, StatusCode::ACCEPTED);
        agent.ended(id).await;
        assert!(!waits(&agent, id).await);
        assert_eq!(agent.send(id, &format!("say `[x](brx-ui:{ui})`")).await, StatusCode::ACCEPTED);
        agent.ended(id).await;
        assert!(!waits(&agent, id).await, "only code");
        assert_eq!(agent.send(id, &format!("say [the form](brx-ui:{ui})")).await, StatusCode::ACCEPTED);
        agent.ended(id).await;
        assert!(waits(&agent, id).await);

        assert_eq!(agent.send(id, "hang").await, StatusCode::ACCEPTED);
        assert!(!waits(&agent, id).await);
        let (code, answered) = answer(&agent, id, ui, Value::Null).await;
        assert_eq!((code, &answered["sent"]), (StatusCode::OK, &json!(false)));
        let path = format!("/sessions/{id}/queue");
        let (_, queue) = agent.call("GET", &path, Some(1), None).await;
        assert_eq!(queue[0]["ui_id"], ui);
        let item = format!("{path}/{}", queue[0]["id"]);
        assert_eq!(agent.call("DELETE", &item, Some(1), None).await.0, StatusCode::CONFLICT);
        let send = format!("{item}/send");
        assert_eq!(agent.call("POST", &send, Some(1), None).await.0, StatusCode::NO_CONTENT);
        agent.ended(id).await;
        let messages = agent.messages(id).await;
        let sent = &messages[messages.len() - 2]["content"][0];
        assert_eq!(sent["ui_answer"]["id"], ui);
        assert!(sent["text"].as_str().unwrap().ends_with("\n\nnull"));
        assert!(uis(&agent, id).await[0]["answered_at"].is_string());

        // Deleting the session deletes its UIs.
        let path = format!("/sessions/{id}");
        assert_eq!(agent.call("DELETE", &path, Some(1), None).await.0, StatusCode::NO_CONTENT);
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM uis")
            .fetch_one(&agent.db)
            .await
            .unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn finds_linked_uis() {
        let ids = |text: &str| linked(text).into_iter().collect::<Vec<_>>();
        assert_eq!(ids("It's [one](brx-ui:12), and\n\n[two]( <brx-ui:3> \"t\")"), [3, 12]);
        assert_eq!(ids("<brx-ui:4> [a][b]\n\n[b]: brx-ui:5\n"), [4, 5]);
        assert_eq!(ids("`[x](brx-ui:1)` brx-ui:2 [x](brx-ui:3"), [0; 0]);
        assert_eq!(ids("```md\n[x](brx-ui:1)\n~~~\n```\n[y](brx-ui:2)"), [2]);
        assert_eq!(ids("[x](brx-ui:99999999999999999999)"), [0; 0]);
    }

    #[test]
    fn says_how_to_show_it() {
        let both = usage(7, &[Display::Inline, Display::Block], true);
        assert!(both.contains("(brx-ui:7), in the middle of a sentence to show it there, or alone"));
        assert!(both.contains("end your turn with that reply"));
        let block = usage(7, &[Display::Block], false);
        assert!(block.ends_with("alone on its line, with an empty line before and after it."));
    }

    #[test]
    fn keeps_the_page_in_its_package() {
        let ui = |path: &str| UiDefinition {
            name: "x".into(),
            description: String::new(),
            params: json!({}),
            path: path.into(),
            display: vec![Display::Block, Display::Unknown],
            answers: false,
        };
        for path in ["/", "/ui/value?a=1..2", "/a..b"] {
            assert_eq!(usable(&ui(path)), Ok(vec![Display::Block]), "{path}");
        }
        for path in ["", "ui", "/../x", "/a/%2E%2e/%2e./x", "/..\\x", "/.\t./x", "https://example.com"] {
            assert!(usable(&ui(path)).is_err(), "{path}");
        }
    }
}
