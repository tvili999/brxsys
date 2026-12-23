//! The agent's tools (see `brxsys-tool-api`): the environments, shells in them, and their files.
//! The model sees them as `environment_<name>` and picks the environment each time. The core
//! checks the input, sends the call to the environment's provider, and formats its answer, so
//! every environment answers the same; the provider keeps the shells, per caller and session.
//! The parameters and limits are the sandbox's tools', with the environment instead of the VM.
//!
//! When the user stops a run that waited for a shell call, the agent cancels the call (see
//! [`cancel`]): its command gets Ctrl-C, and the shell stays open. A dropped connection alone
//! interrupts nothing, as the agent restarting drops them too.

use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, State},
    http::StatusCode,
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use brxsys_environment_provider_api::{
    Entry, FILE_READ_PATH, FILE_WRITE_PATH, FileRead, FileWrite, MAX_FILE_BYTES,
    MAX_SHELL_TIMEOUT_SECS, SHELL_CLOSE_PATH, SHELL_LIST_PATH, SHELL_RUN_PATH, SHELL_SEND_PATH,
    SHELL_WAIT_PATH, ShellClose, ShellInfo, ShellList, ShellReport, ShellRun, ShellSend,
    ShellStatus, ShellTarget, ShellWait, Status, valid_name, valid_shell_name,
};
use brxsys_tool_api::{
    CANCEL, Content, TOOLS_PATH, ToolCall, ToolDefinition, ToolOutput, image_info,
};
use futures_util::future::join_all;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    AppState,
    error::ApiError,
    registry::{EnvironmentView, label},
    user::Caller,
};

const DEFAULT_TIMEOUT: u64 = 120;
const DEFAULT_WAIT: u64 = 60;
const DEFAULT_SEND_WAIT: u64 = 5;
/// Lines `read_file` returns unless asked for fewer, and how long one may be.
const DEFAULT_LINES: usize = 2000;
const MAX_LINE_CHARS: usize = 2000;
/// What `read_file` returns at most.
const MAX_READ_BYTES: usize = 256 * 1024;
/// How much of a shell's output the model sees: the start and the end.
const SHOW_HEAD: usize = 8 * 1024;
const SHOW_TAIL: usize = 24 * 1024;
/// What a provider gets on top of a shell call's own timeout, to answer.
const SHELL_SLACK: Duration = Duration::from_secs(30);
/// How long a provider gets for a file or a quick shell call.
const CALL_TIMEOUT: Duration = Duration::from_secs(120);
/// How long listing a session's shells may take, per environment.
const SHELL_LIST_TIMEOUT: Duration = Duration::from_secs(5);
/// How long interrupting a cancelled call's command waits for it to end.
const INTERRUPT_WAIT: u64 = 2;
/// How long what an interrupted command wrote is kept for the session's next call of its shell:
/// as long as a provider keeps a shell without use.
const KEEP_INTERRUPTED: Duration = Duration::from_secs(30 * 60);
/// The biggest tool call the core takes: a file of `MAX_FILE_BYTES` as a JSON string, whose escapes
/// can make it several times longer, and `edit_file` carries two texts (axum's default is 2 MB).
const MAX_CALL_BYTES: usize = 64 * 1024 * 1024;

pub fn router() -> Router<AppState> {
    Router::new()
        .route(TOOLS_PATH, get(list))
        .route(
            &format!("{TOOLS_PATH}/{{name}}"),
            post(call).layer(DefaultBodyLimit::max(MAX_CALL_BYTES)),
        )
        .route(
            &format!("{TOOLS_PATH}/{{name}}/{CANCEL}"),
            post(cancel).layer(DefaultBodyLimit::max(MAX_CALL_BYTES)),
        )
}

/// What the commands that cancels interrupted wrote until then (see [`cancel`]), by session,
/// environment and shell: the interrupt took it from the provider, so the session's next call of
/// the shell shows it first.
#[derive(Default)]
pub struct Interrupted(Mutex<HashMap<ShellKey, (Instant, String)>>);

/// A shell: its session, environment and name.
type ShellKey = (String, String, String);

impl Interrupted {
    fn key(target: &ShellTarget) -> ShellKey {
        (
            target.session.clone(),
            target.environment.clone(),
            target.shell.clone(),
        )
    }

    fn keep(&self, target: &ShellTarget, text: String) {
        let mut kept = self.0.lock().unwrap();
        kept.retain(|_, (at, _)| at.elapsed() < KEEP_INTERRUPTED);
        kept.insert(Self::key(target), (Instant::now(), text));
    }

    fn take(&self, target: &ShellTarget) -> Option<String> {
        let kept = self.0.lock().unwrap().remove(&Self::key(target));
        kept.filter(|(at, _)| at.elapsed() < KEEP_INTERRUPTED)
            .map(|(_, text)| text)
    }
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> ToolDefinition {
    ToolDefinition {
        name: name.into(),
        description: description.into(),
        input_schema: json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        }),
        requires_approval: false,
    }
}

fn definitions() -> Vec<ToolDefinition> {
    let environment = json!({
        "type": "string",
        "description": "The environment's name, from environment_list.",
    });
    let shell = json!({
        "type": "string",
        "description": "Which of the session's shells in the environment: each name is its own terminal.",
        "default": "main",
    });
    let timeout = |default: u64| {
        json!({
            "type": "integer",
            "minimum": 1,
            "maximum": MAX_SHELL_TIMEOUT_SECS,
            "default": default,
            "description": "Seconds to wait for the command to finish.",
        })
    };
    let path = json!({ "type": "string", "description": "An absolute path in the environment." });
    vec![
        tool(
            "list",
            "List the environments the agent can work in (VMs, containers, remote machines, from \
             whichever provider has them): name, status, provider, details, whether commands can \
             run in it now, and this session's shells in it. Shell and file tools take an \
             environment's name. The user creates environments on the Environments page.",
            json!({}),
            &[],
        ),
        tool(
            "shell",
            "Run a command in a persistent bash shell in an environment, as root. The shell keeps \
             its state between calls like a terminal (working directory, variables, background \
             jobs); each shell name is its own terminal, so use another one (e.g. \"server\") for \
             something long-running such as a dev server. Returns the output (stdout and stderr \
             together) and the exit code. A command that doesn't finish within the timeout keeps \
             running: then environment_shell_wait gets more of its output, and \
             environment_shell_send gives it input or interrupts it. There is no pager and apt \
             doesn't ask; avoid commands that wait for input, or answer them with \
             environment_shell_send. Shells close after 30 minutes without use, and when the \
             environment restarts. BRX_URL and BRX_API_KEY in the environment reach the brxsys \
             system and its packages, e.g. curl -H \"Authorization: Bearer $BRX_API_KEY\" \
             \"$BRX_URL/pkg/<package>/...\"; don't print the key.",
            json!({
                "environment": environment,
                "command": { "type": "string", "description": "Bash, any number of lines." },
                "shell": shell,
                "timeout": timeout(DEFAULT_TIMEOUT),
            }),
            &["environment", "command"],
        ),
        tool(
            "shell_wait",
            "Wait for the command running in a shell to finish, up to the timeout. Returns the \
             output it wrote since the last call, and whether it's done.",
            json!({ "environment": environment, "shell": shell, "timeout": timeout(DEFAULT_WAIT) }),
            &["environment"],
        ),
        tool(
            "shell_send",
            "Send input to the command running in a shell (as typed: end the text with \\n to \
             press Enter), or interrupt it with Ctrl-C. Then waits up to the timeout, and returns \
             its new output.",
            json!({
                "environment": environment,
                "shell": shell,
                "text": { "type": "string" },
                "interrupt": { "type": "boolean", "description": "Press Ctrl-C (after the text)." },
                "timeout": timeout(DEFAULT_SEND_WAIT),
            }),
            &["environment"],
        ),
        tool(
            "shell_close",
            "Close one of the session's shells, ending whatever runs in it.",
            json!({ "environment": environment, "shell": shell }),
            &["environment"],
        ),
        tool(
            "read_file",
            "Read a text file in an environment. Returns its lines numbered, like `cat -n`; a \
             long file is read in parts with offset and limit. For a directory, returns its \
             entries. A PNG, JPEG, GIF or WebP image comes back as an image you can see (e.g. a \
             screenshot, to check how a page looks), with its size.",
            json!({
                "environment": environment,
                "path": path,
                "offset": { "type": "integer", "minimum": 1, "description": "The first line to read (1 is the first)." },
                "limit": { "type": "integer", "minimum": 1, "description": format!("How many lines; {DEFAULT_LINES} by default.") },
            }),
            &["environment", "path"],
        ),
        tool(
            "write_file",
            "Write a file in an environment, replacing it if it's there (its owner and mode \
             stay), or creating it and its directories (owned by root). For changing part of a \
             file, use environment_edit_file.",
            json!({ "environment": environment, "path": path, "content": { "type": "string" } }),
            &["environment", "path", "content"],
        ),
        tool(
            "edit_file",
            "Replace text in a file in an environment. old_text must be in the file exactly once \
             (give enough of the surroundings to make it unique), unless replace_all is set, \
             which replaces every one. Read the file first: the text must match exactly, \
             whitespace included.",
            json!({
                "environment": environment,
                "path": path,
                "old_text": { "type": "string" },
                "new_text": { "type": "string" },
                "replace_all": { "type": "boolean", "default": false },
            }),
            &["environment", "path", "old_text", "new_text"],
        ),
    ]
}

async fn list(_caller: Caller) -> Json<Vec<ToolDefinition>> {
    Json(definitions())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListInput {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShellInput {
    environment: String,
    command: String,
    #[serde(default = "main")]
    shell: String,
    timeout: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShellWaitInput {
    environment: String,
    #[serde(default = "main")]
    shell: String,
    timeout: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShellSendInput {
    environment: String,
    #[serde(default = "main")]
    shell: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    interrupt: bool,
    timeout: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ShellCloseInput {
    environment: String,
    #[serde(default = "main")]
    shell: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadInput {
    environment: String,
    path: String,
    offset: Option<usize>,
    limit: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WriteInput {
    environment: String,
    path: String,
    content: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EditInput {
    environment: String,
    path: String,
    old_text: String,
    new_text: String,
    #[serde(default)]
    replace_all: bool,
}

fn main() -> String {
    "main".into()
}

/// Runs a tool. What the model got wrong, or what went wrong in the environment, is the tool's
/// error; HTTP errors are for calls that aren't calls (unknown tool, no caller).
async fn call(
    Caller(caller): Caller,
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(call): Json<ToolCall>,
) -> Result<Json<ToolOutput>, ApiError> {
    if !definitions().iter().any(|tool| tool.name == name) {
        return Err(ApiError::NotFound(format!("there's no tool {name}")));
    }
    // Shells are kept per calling package (or user) and its session.
    let session = format!("{caller}/{}", call.session);
    let output = match name.as_str() {
        "read_file" => read_tool(&state, call.input).await,
        _ => run(&state, &session, &name, call.input)
            .await
            .map(ToolOutput::text),
    };
    Ok(Json(output.unwrap_or_else(ToolOutput::error)))
}

/// A call the agent gave up because its run was stopped (see `brxsys-tool-api`): the command a
/// shell call waited for gets Ctrl-C, in that session's shell only, if it still runs. Other
/// tools have nothing to cancel. What goes wrong is only logged: the run is over.
async fn cancel(
    Caller(caller): Caller,
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(call): Json<ToolCall>,
) -> Result<StatusCode, ApiError> {
    if !definitions().iter().any(|tool| tool.name == name) {
        return Err(ApiError::NotFound(format!("there's no tool {name}")));
    }
    let session = format!("{caller}/{}", call.session);
    if let Err(err) = interrupt(&state, &session, &name, call.input).await {
        tracing::info!(tool = name, %err, "couldn't interrupt a cancelled call's command");
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn interrupt(state: &AppState, session: &str, name: &str, value: Value) -> Result<(), String> {
    let (environment, shell) = match name {
        "shell" => {
            let input: ShellInput = input(value)?;
            (input.environment, input.shell)
        }
        "shell_wait" => {
            let input: ShellWaitInput = input(value)?;
            (input.environment, input.shell)
        }
        "shell_send" => {
            let input: ShellSendInput = input(value)?;
            (input.environment, input.shell)
        }
        _ => return Ok(()),
    };
    let shells = Shells { state, session };
    let (provider, target) = shells.target(environment, shell).await?;
    // A command that ended meanwhile is left alone, and so is its shell.
    let list = ShellList {
        environment: target.environment.clone(),
        session: session.to_owned(),
    };
    let open: Vec<ShellInfo> = state
        .registry
        .post(&provider, SHELL_LIST_PATH, &list, SHELL_LIST_TIMEOUT)
        .await?;
    if !open.iter().any(|info| info.name == target.shell && info.running) {
        return Ok(());
    }
    let send = ShellSend {
        target: target.clone(),
        text: String::new(),
        interrupt: true,
        timeout_secs: INTERRUPT_WAIT,
    };
    let text = shells
        .report(&provider, SHELL_SEND_PATH, &send, INTERRUPT_WAIT)
        .await?;
    state.interrupted.keep(&target, text);
    Ok(())
}

/// `read_file`, which may answer with an image.
async fn read_tool(state: &AppState, value: Value) -> Result<ToolOutput, String> {
    let input: ReadInput = input(value)?;
    let view = usable(state, &input.environment).await?;
    read_file(state, &view, &input).await
}

fn input<T: for<'de> Deserialize<'de>>(input: Value) -> Result<T, String> {
    serde_json::from_value(input).map_err(|err| format!("invalid input: {err}"))
}

/// A shell call in the provider, and its report as the model sees it.
struct Shells<'a> {
    state: &'a AppState,
    session: &'a str,
}

impl Shells<'_> {
    async fn target(
        &self,
        environment: String,
        shell: String,
    ) -> Result<(String, ShellTarget), String> {
        check_shell_name(&shell)?;
        let view = find(self.state, &environment).await?;
        Ok((
            view.provider,
            ShellTarget {
                environment,
                session: self.session.to_owned(),
                shell,
            },
        ))
    }

    async fn report<B: serde::Serialize>(
        &self,
        provider: &str,
        path: &str,
        body: &B,
        timeout: u64,
    ) -> Result<String, String> {
        let report: ShellReport = self
            .state
            .registry
            .post(
                provider,
                path,
                body,
                Duration::from_secs(timeout) + SHELL_SLACK,
            )
            .await?;
        Ok(text(&report, timeout))
    }

    /// The report of a call of the shell, after what its command wrote until a stop interrupted
    /// it, if one did since the session's last call of it.
    fn after_interrupt(&self, target: &ShellTarget, text: String) -> String {
        match self.state.interrupted.take(target) {
            Some(earlier) => format!(
                "[the command in this shell was interrupted when the last run was stopped; \
                 until then it wrote:]\n{earlier}\n\n{text}"
            ),
            None => text,
        }
    }
}

async fn run(state: &AppState, session: &str, name: &str, value: Value) -> Result<String, String> {
    let shells = Shells { state, session };
    match name {
        "list" => {
            // No input is as good as an empty one; unknown fields are refused, as elsewhere.
            if !value.is_null() {
                input::<ListInput>(value)?;
            }
            environment_list(state, session).await
        }
        "shell" => {
            let input: ShellInput = input(value)?;
            let timeout = seconds(input.timeout, DEFAULT_TIMEOUT);
            check_shell_name(&input.shell)?;
            let view = usable(state, &input.environment).await?;
            let call = ShellRun {
                target: ShellTarget {
                    environment: input.environment,
                    session: session.to_owned(),
                    shell: input.shell,
                },
                command: input.command,
                timeout_secs: timeout,
            };
            let text = shells
                .report(&view.provider, SHELL_RUN_PATH, &call, timeout)
                .await?;
            Ok(shells.after_interrupt(&call.target, text))
        }
        "shell_wait" => {
            let input: ShellWaitInput = input(value)?;
            let timeout = seconds(input.timeout, DEFAULT_WAIT);
            let (provider, target) = shells.target(input.environment, input.shell).await?;
            let call = ShellWait {
                target,
                timeout_secs: timeout,
            };
            let text = shells
                .report(&provider, SHELL_WAIT_PATH, &call, timeout)
                .await?;
            Ok(shells.after_interrupt(&call.target, text))
        }
        "shell_send" => {
            let input: ShellSendInput = input(value)?;
            if input.text.is_empty() && !input.interrupt {
                return Err("give text to send, or interrupt".into());
            }
            let timeout = seconds(input.timeout, DEFAULT_SEND_WAIT);
            let (provider, target) = shells.target(input.environment, input.shell).await?;
            let call = ShellSend {
                target,
                text: input.text,
                interrupt: input.interrupt,
                timeout_secs: timeout,
            };
            let text = shells
                .report(&provider, SHELL_SEND_PATH, &call, timeout)
                .await?;
            Ok(shells.after_interrupt(&call.target, text))
        }
        "shell_close" => {
            let input: ShellCloseInput = input(value)?;
            let (provider, target) = shells.target(input.environment, input.shell).await?;
            let name = target.shell.clone();
            state.interrupted.take(&target);
            state
                .registry
                .post_empty(
                    &provider,
                    SHELL_CLOSE_PATH,
                    &ShellClose { target },
                    CALL_TIMEOUT,
                )
                .await?;
            Ok(format!("closed the shell {name:?}"))
        }
        "write_file" => {
            let input: WriteInput = input(value)?;
            let view = usable(state, &input.environment).await?;
            write_file(state, &view, &input.path, input.content.into_bytes()).await?;
            Ok(format!("wrote {}", input.path))
        }
        "edit_file" => {
            let input: EditInput = input(value)?;
            let view = usable(state, &input.environment).await?;
            edit_file(state, &view, &input).await
        }
        _ => Err(format!("there's no tool {name}")),
    }
}

fn seconds(timeout: Option<u64>, default: u64) -> u64 {
    timeout.unwrap_or(default).clamp(1, MAX_SHELL_TIMEOUT_SECS)
}

fn check_shell_name(name: &str) -> Result<(), String> {
    if valid_shell_name(name) {
        Ok(())
    } else {
        Err("a shell's name is up to 32 letters, digits, - and _".into())
    }
}

/// The report as the model sees it, as the sandbox's tools have it.
fn text(report: &ShellReport, timeout: u64) -> String {
    let mut text = String::new();
    if let Some(why) = &report.replaced {
        text.push_str(&format!(
            "[a new shell: the last one with this name ended ({why})]\n"
        ));
    }
    text.push_str(&show(&report.output));
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&match &report.status {
        ShellStatus::Exited { code } => format!("[exit code {code}]"),
        ShellStatus::Running => format!(
            "[still running after {timeout} s: environment_shell_wait waits for more, \
             environment_shell_send gives it input or interrupts it]"
        ),
        ShellStatus::Idle => "[nothing is running in this shell]".into(),
        ShellStatus::Ended { reason } => format!("[the shell ended: {reason}]"),
        ShellStatus::Unknown => "[the shell is in a state this version doesn't know]".into(),
    });
    text
}

/// The start and the end of long output, saying how much is left out.
fn show(output: &str) -> String {
    if output.len() <= SHOW_HEAD + SHOW_TAIL {
        return output.to_owned();
    }
    let head = output.floor_char_boundary(SHOW_HEAD);
    let tail = output.ceil_char_boundary(output.len() - SHOW_TAIL);
    format!(
        "{}\n[... {} bytes left out ...]\n{}",
        &output[..head],
        tail - head,
        &output[tail..]
    )
}

async fn environment_list(state: &AppState, session: &str) -> Result<String, String> {
    let snapshot = state.registry.fresh().await;
    let mut lines = Vec::new();
    if let Some(error) = &snapshot.error {
        lines.push(format!("[{error}]"));
    }
    let shells = join_all(snapshot.environments.iter().map(|view| async move {
        if !view.environment.ready || view.conflict.is_some() {
            return Vec::new();
        }
        let call = ShellList {
            environment: view.environment.name.clone(),
            session: session.to_owned(),
        };
        state
            .registry
            .post::<_, Vec<ShellInfo>>(&view.provider, SHELL_LIST_PATH, &call, SHELL_LIST_TIMEOUT)
            .await
            .unwrap_or_default()
    }))
    .await;
    for (view, shells) in snapshot.environments.iter().zip(shells) {
        let env = &view.environment;
        let mut parts = vec![
            env.status.as_str().to_owned(),
            format!("provider {}", label(&view.provider_name, &view.provider)),
        ];
        parts.extend(env.details.iter().cloned());
        parts.push(readiness(view).into());
        if let Some(reason) = &env.reason {
            parts.push(reason.clone());
        }
        if let Some(conflict) = view
            .conflict
            .as_ref()
            .filter(|c| env.reason.as_ref() != Some(*c))
        {
            parts.push(conflict.clone());
        }
        if !shells.is_empty() {
            let shells: Vec<_> = shells
                .iter()
                .map(|shell| {
                    format!(
                        "{} ({})",
                        shell.name,
                        if shell.running { "running" } else { "idle" }
                    )
                })
                .collect();
            parts.push(format!("shells: {}", shells.join(", ")));
        }
        lines.push(format!("- {}: {}", env.name, parts.join(", ")));
    }
    for provider in &snapshot.providers {
        if let Some(error) = &provider.error {
            lines.push(format!(
                "[the provider {} can't be reached: {error}]",
                label(&provider.name, &provider.package)
            ));
        }
    }
    if snapshot.environments.is_empty() {
        lines.push(
            "There are no environments. The user can create one on the Environments page.".into(),
        );
    }
    Ok(lines.join("\n"))
}

fn readiness(view: &EnvironmentView) -> &'static str {
    match (view.environment.ready, view.environment.status) {
        (true, _) => "commands can run",
        (false, Status::Running | Status::Starting) => "starting: commands can't run yet",
        (false, _) => "commands can't run",
    }
}

/// The environment the name is, from the core's list (asked again if it isn't there).
async fn find(state: &AppState, name: &str) -> Result<EnvironmentView, String> {
    let missing = || format!("there's no environment called {name:?}; environment_list has them");
    if !valid_name(name) {
        return Err(missing());
    }
    if let Some(view) = state.registry.snapshot().owned(name) {
        return Ok(view.clone());
    }
    // It may be new: ask the providers now.
    state
        .registry
        .newer_than(Duration::ZERO)
        .await
        .owned(name)
        .cloned()
        .ok_or_else(missing)
}

/// The environment, ready for commands and files.
async fn usable(state: &AppState, name: &str) -> Result<EnvironmentView, String> {
    let mut view = find(state, name).await?;
    if !view.environment.ready {
        // It may have become ready since the last look.
        if let Some(fresh) = state.registry.newer_than(Duration::ZERO).await.owned(name) {
            view = fresh.clone();
        }
    }
    let env = &view.environment;
    if env.ready {
        return Ok(view);
    }
    let reason = env
        .reason
        .as_deref()
        .map(|r| format!(": {r}"))
        .unwrap_or_default();
    Err(match env.status {
        Status::Running | Status::Starting => {
            format!("{name} is still starting{reason}; try again in a few seconds")
        }
        Status::Unavailable => format!("{name} is unavailable{reason}"),
        status => format!("{name} isn't running ({}){reason}", status.as_str()),
    })
}

fn absolute(path: &str) -> Result<&str, String> {
    if path.starts_with('/') && !path.contains('\0') {
        Ok(path)
    } else {
        Err(format!("{path:?} isn't an absolute path"))
    }
}

async fn read(state: &AppState, view: &EnvironmentView, path: &str) -> Result<Entry, String> {
    let call = FileRead {
        environment: view.environment.name.clone(),
        path: absolute(path)?.to_owned(),
        max_bytes: MAX_FILE_BYTES,
    };
    state
        .registry
        .post(&view.provider, FILE_READ_PATH, &call, CALL_TIMEOUT)
        .await
}

/// A file's text, for the file tools.
fn text_file(path: &str, entry: Entry) -> Result<String, String> {
    match entry {
        Entry::File { content } => {
            if content[..content.len().min(8192)].contains(&0) {
                return Err(format!("{path} is a binary file ({} bytes)", content.len()));
            }
            Ok(String::from_utf8_lossy(&content).into_owned())
        }
        Entry::TooBig { size } => Err(format!("{path} is too big ({size} bytes); use the shell")),
        Entry::Directory { .. } => Err(format!("{path} is a directory")),
        Entry::Symlink { target } => Err(format!("{path} is a link to {target}")),
        Entry::Missing => Err(format!("{path} doesn't exist")),
    }
}

async fn read_file(
    state: &AppState,
    view: &EnvironmentView,
    input: &ReadInput,
) -> Result<ToolOutput, String> {
    let text = match read(state, view, &input.path).await? {
        Entry::Directory { mut entries } => {
            entries.sort();
            return Ok(ToolOutput::text(format!(
                "{} is a directory: {}",
                input.path,
                if entries.is_empty() {
                    "empty".into()
                } else {
                    entries.join(", ")
                }
            )));
        }
        // Images by their content, whatever their name; offset and limit don't apply.
        Entry::File { content } => match image(&input.path, &content) {
            Some(image) => return Ok(image),
            None => text_file(&input.path, Entry::File { content })?,
        },
        entry => text_file(&input.path, entry)?,
    };
    Ok(ToolOutput::text(numbered(
        &text,
        input.offset.unwrap_or(1),
        input.limit.unwrap_or(DEFAULT_LINES),
    )))
}

/// A PNG, JPEG, GIF or WebP file (by its content) as an image for the model, after a line on
/// what it is, as the sandbox has it; `None` for other files.
fn image(path: &str, content: &[u8]) -> Option<ToolOutput> {
    let info = image_info(content)?;
    let kind = info
        .mime_type
        .trim_start_matches("image/")
        .to_ascii_uppercase();
    let text = format!(
        "{path}: {kind} image, {}x{} pixels, {}",
        info.width,
        info.height,
        file_size(content.len())
    );
    Some(ToolOutput {
        content: vec![
            Content::Text { text },
            Content::image(info.mime_type, STANDARD.encode(content)),
        ],
        is_error: false,
    })
}

fn file_size(bytes: usize) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{:.1} KB", bytes as f64 / 1024.0),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

/// Lines from `offset` (1-based), numbered, as many as fit.
fn numbered(text: &str, offset: usize, limit: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    if lines.is_empty() {
        return "[the file is empty]".into();
    }
    let first = offset.max(1);
    if first > lines.len() {
        return format!("[the file has {} lines]", lines.len());
    }
    let mut out = String::new();
    let mut last = first - 1;
    for (index, line) in lines.iter().enumerate().skip(first - 1).take(limit) {
        let line = match line.char_indices().nth(MAX_LINE_CHARS) {
            Some((cut, _)) => format!("{}[... line cut]", &line[..cut]),
            None => (*line).to_owned(),
        };
        let entry = format!("{:>6}\t{line}\n", index + 1);
        if out.len() + entry.len() > MAX_READ_BYTES {
            break;
        }
        out.push_str(&entry);
        last = index + 1;
    }
    if last < lines.len() {
        out.push_str(&format!(
            "[lines {first}-{last} of {}: read on with offset {}]",
            lines.len(),
            last + 1
        ));
    }
    out
}

async fn write_file(
    state: &AppState,
    view: &EnvironmentView,
    path: &str,
    content: Vec<u8>,
) -> Result<(), String> {
    if content.len() as u64 > MAX_FILE_BYTES {
        return Err(format!("that's more than {MAX_FILE_BYTES} bytes"));
    }
    let call = FileWrite {
        environment: view.environment.name.clone(),
        path: absolute(path)?.to_owned(),
        content,
    };
    state
        .registry
        .post_empty(&view.provider, FILE_WRITE_PATH, &call, CALL_TIMEOUT)
        .await
        .map_err(|err| format!("couldn't write {path}: {err}"))
}

async fn edit_file(
    state: &AppState,
    view: &EnvironmentView,
    input: &EditInput,
) -> Result<String, String> {
    if input.old_text.is_empty() {
        return Err("old_text is empty".into());
    }
    let text = text_file(&input.path, read(state, view, &input.path).await?)?;
    let count = text.matches(&input.old_text).count();
    match (count, input.replace_all) {
        (0, _) => {
            return Err(format!(
                "old_text isn't in {}: read the file and copy the text exactly",
                input.path
            ));
        }
        (1, _) | (_, true) => {}
        (count, false) => {
            return Err(format!(
                "old_text is in {} {count} times: give more of the surroundings, or set \
                 replace_all",
                input.path
            ));
        }
    }
    let edited = text.replace(&input.old_text, &input.new_text);
    write_file(state, view, &input.path, edited.into_bytes()).await?;
    Ok(format!(
        "edited {}: {count} replacement{}",
        input.path,
        if count == 1 { "" } else { "s" }
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_lines() {
        assert_eq!(
            numbered("a\nb\nc\n", 2, 1),
            "     2\tb\n[lines 2-2 of 3: read on with offset 3]"
        );
        assert_eq!(numbered("a\nb", 1, 10), "     1\ta\n     2\tb\n");
        assert_eq!(numbered("a", 5, 10), "[the file has 1 lines]");
        assert_eq!(numbered("", 1, 10), "[the file is empty]");
    }

    #[test]
    fn defines_tools_with_plain_names() {
        for tool in definitions() {
            assert!(
                tool.name
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c == '_')
            );
            assert_eq!(tool.input_schema["type"], "object");
        }
    }

    #[test]
    fn formats_reports_as_the_sandbox_does() {
        let report = |output: &str, status| ShellReport {
            output: output.into(),
            status,
            replaced: None,
        };
        assert_eq!(
            text(&report("hi", ShellStatus::Exited { code: 0 }), 5),
            "hi\n[exit code 0]"
        );
        assert!(text(&report("", ShellStatus::Running), 7).starts_with("[still running after 7 s"));
        let replaced = ShellReport {
            replaced: Some("the VM restarted".into()),
            ..report("", ShellStatus::Idle)
        };
        assert_eq!(
            text(&replaced, 5),
            "[a new shell: the last one with this name ended (the VM restarted)]\n\
             [nothing is running in this shell]"
        );
        let long = "é".repeat(SHOW_HEAD + SHOW_TAIL);
        let shown = show(&long);
        assert!(shown.contains("bytes left out"));
        assert!(shown.len() < SHOW_HEAD + SHOW_TAIL + 100);
    }
}
