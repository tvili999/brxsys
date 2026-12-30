//! Answering through `claude -p`, streaming stream-json. Built-in tools are off; the request's
//! tools are given to it as MCP tools (see `mcp.rs`).
//!
//! A caller's `session` maps to a Claude Code session, five ways:
//! - **Waiting:** a reply that calls tools ends the answer, but `claude` goes on: it waits inside
//!   the tool calls. When the next request brings exactly their results, they answer the calls and
//!   the same process streams on.
//! - **Resumed:** when a request continues the conversation as the last answer left it, with a new
//!   message, that session is resumed with only the message, so Claude Code keeps its history and
//!   prompt cache.
//! - **Gone back:** when a request goes on from an earlier state of its conversation (e.g. finished
//!   work was replaced by a note, or the last answer was cut off), the session is forked at the last
//!   point they share, with all that came since in one prompt. The points before it stay, also those in
//!   the sessions it was forked from, so going back again and again still starts from the same place.
//! - **Branched:** when a new session's `branch_of` names a conversation its messages start with,
//!   that one's session is forked (`--fork-session`) with only what's new. The original may be
//!   answering or waiting meanwhile, and its session file then has more than the messages it's known
//!   to match, such as half a reply. So a fork always starts at a point where they did match: the
//!   end of one of its answers, by the uuid of the last message (`--resume-session-at`).
//! - **Fresh:** otherwise (no session id, a restart, a compacted conversation, or a session that Claude
//!   Code has lost), a new session starts from the conversation written out as text, tool calls included.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};

use brxsys_provider_api::{ContentBlock, Event, Message, MessagesRequest, Role, StopReason, Usage};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, Command},
    sync::mpsc,
    task::JoinHandle,
};

use crate::{
    account::Account,
    mcp::{self, Bridge},
};

/// How much of stderr is kept, for when `claude` fails without saying why on stdout.
const STDERR_TAIL: usize = 2000;
/// How long a `claude` waits in its tool calls for their results before it's given up. More than
/// the agent waits for a tool.
const WAIT_LIMIT: Duration = Duration::from_secs(30 * 60);
/// What `claude` waits for one MCP call, in ms: longer than the wait above, so it's never what ends
/// it.
const MCP_TOOL_TIMEOUT: &str = "3600000";
/// How long after a fork that couldn't start it's tried again. `claude` writes its session file
/// some 50 ms behind its output, so the point of an answer that just ended may not be there yet.
const FORK_RETRY: Duration = Duration::from_millis(200);

pub struct Sessions {
    /// Where every run starts. Claude Code files its sessions by working directory, so it must
    /// stay the same for them to resume; with no file tools, it's never read.
    workdir: PathBuf,
    bridge: Arc<Bridge>,
    conversations: Mutex<HashMap<String, Arc<tokio::sync::Mutex<Conversation>>>>,
    /// Where the callers' conversations can be branched or gone back to. Apart from the conversations,
    /// whose locks are held for whole answers.
    trunks: Mutex<HashMap<String, Trunk>>,
}

/// A conversation as others can branch from it, and it can go back in itself.
#[derive(Default)]
struct Trunk {
    transcript: Arc<Vec<Fingerprint>>,
    /// The ends of its answers, in order.
    points: Vec<Point>,
}

/// The end of an answer, where a Claude Code session can be forked.
#[derive(Clone)]
struct Point {
    claude_session: String,
    /// The uuid of its last message.
    at: String,
    /// How many of the conversation's messages the session holds up to there.
    messages: usize,
}

/// A caller's conversation as Claude Code has it.
#[derive(Default)]
struct Conversation {
    /// Its session, and the messages the session holds.
    claude_session: Option<String>,
    transcript: Arc<Vec<Fingerprint>>,
    waiting: Option<Waiting>,
    /// Counts the waits, so the limit of an old one doesn't end a newer one.
    waits: u64,
}

/// A `claude` waiting in tool calls for their results.
struct Waiting {
    process: Process,
    /// The calls' ids.
    calls: Vec<String>,
    number: u64,
}

/// What tells messages apart, for whether a request goes on from where Claude Code is.
#[derive(PartialEq, Eq, Debug)]
struct Fingerprint {
    role: Role,
    text: String,
    tool_uses: Vec<String>,
    tool_results: Vec<String>,
}

impl Fingerprint {
    fn of(message: &Message) -> Self {
        Self {
            role: message.role,
            text: message.text(),
            tool_uses: message.tool_uses().map(|(id, _, _)| id.to_owned()).collect(),
            tool_results: message
                .tool_results()
                .map(|(id, _, _)| id.to_owned())
                .collect(),
        }
    }
}

fn fingerprints(messages: &[Message]) -> Vec<Fingerprint> {
    messages.iter().map(Fingerprint::of).collect()
}

impl Sessions {
    pub fn new(workdir: PathBuf, bridge: Arc<Bridge>) -> Arc<Self> {
        Arc::new(Self {
            workdir,
            bridge,
            conversations: Mutex::default(),
            trunks: Mutex::default(),
        })
    }

    fn conversation(&self, session: &str) -> Arc<tokio::sync::Mutex<Conversation>> {
        let mut conversations = self.conversations.lock().unwrap();
        Arc::clone(conversations.entry(session.to_owned()).or_default())
    }

    /// Notes that the session's Claude Code session holds the transcript, up to the message `at`. The
    /// points before stay as far as the conversation is still the same.
    fn add_point(
        &self,
        session: &str,
        claude_session: &str,
        transcript: Arc<Vec<Fingerprint>>,
        at: String,
    ) {
        let mut trunks = self.trunks.lock().unwrap();
        let trunk = trunks.entry(session.to_owned()).or_default();
        let held = trunk.transcript.iter().zip(transcript.iter());
        let common = held.take_while(|(held, now)| held == now).count();
        trunk.points.retain(|point| point.messages <= common);
        trunk.points.push(Point {
            claude_session: claude_session.to_owned(),
            at,
            messages: transcript.len(),
        });
        trunk.transcript = transcript;
    }

    /// The last point of the conversation that the messages go on from.
    fn point(&self, conversation: &str, earlier: &[Message]) -> Option<Point> {
        let trunks = self.trunks.lock().unwrap();
        let trunk = trunks.get(conversation)?;
        let common = trunk
            .transcript
            .iter()
            .zip(earlier)
            .take_while(|(held, message)| **held == Fingerprint::of(message))
            .count();
        let mut points = trunk.points.iter().rev();
        points.find(|point| point.messages <= common).cloned()
    }

    /// Forgets the points of a conversation whose sessions Claude Code has lost.
    fn forget_points(&self, conversation: &str) {
        self.trunks.lock().unwrap().remove(conversation);
    }
}

/// Answers the request onto `tx`, ending with `stop` or `error`. Stops early when `tx`'s
/// receiver goes away (the caller left), killing `claude`.
pub async fn answer(
    account: &Account,
    sessions: &Sessions,
    request: MessagesRequest,
    tx: mpsc::Sender<Event>,
) {
    let Some(token) = account.token() else {
        let message = "Claude Code isn't signed in: add a token in its settings";
        let _ = tx
            .send(Event::error(message, false))
            .await;
        return;
    };
    let (last, earlier) = request.messages.split_last().expect("checked by the handler");

    // One answer at a time per conversation: a new request waits for the last one, which ends as
    // soon as its caller has gone.
    let conversation = request
        .session
        .as_deref()
        .map(|session| sessions.conversation(session));
    let mut held = match &conversation {
        Some(conversation) => Some(conversation.lock().await),
        None => None,
    };
    let goes_on = held
        .as_deref()
        .is_some_and(|held| *held.transcript == fingerprints(earlier));

    let start = |session: &str, origin: Origin| {
        let input = not_a_command(match &origin {
            Origin::Fresh => render(earlier, last),
            Origin::Resumed => prompt(last),
            Origin::Forked(point) => render_since(BRANCH_INTRO, earlier, last, point.messages),
            Origin::GoneBack(point) => render_since(BACK_INTRO, earlier, last, point.messages),
        });
        let start = Start {
            claude: account.claude().into(),
            workdir: sessions.workdir.clone(),
            token: token.clone(),
            session: session.to_owned(),
            origin,
        };
        start.spawn(&request, &input, &sessions.bridge)
    };

    // The results for a waiting `claude`: they answer its calls.
    let waiting = held.as_deref_mut().and_then(|held| held.waiting.take());
    let mut process = match waiting {
        Some(waiting) if goes_on && answers(last, &waiting.calls) => {
            let endpoint = waiting.process.endpoint.as_ref().map(|opened| &opened.endpoint);
            for (id, content, is_error) in last.tool_results() {
                if let Some(endpoint) = endpoint {
                    endpoint.answer(id, content, is_error);
                }
            }
            tracing::debug!(session = request.session.as_deref(), "continuing");
            Some(waiting.process)
        }
        // Anything else: it isn't wanted any more.
        _ => None,
    };

    // What to try next when the session can't be opened.
    let mut fallbacks = Vec::new();
    let mut claude_session = match process {
        Some(_) => held
            .as_deref()
            .and_then(|held| held.claude_session.clone())
            .unwrap_or_default(),
        None => {
            let resume = held
                .as_deref()
                .and_then(|held| held.claude_session.clone())
                .filter(|_| goes_on && last.tool_results().next().is_none());
            // A branch leaves its original only once: with an answer, it's on its own.
            let is_new = held.as_deref().is_none_or(|held| held.transcript.is_empty());
            let from = if is_new { &request.branch_of } else { &request.session };
            let point = from
                .as_deref()
                .filter(|_| resume.is_none())
                .and_then(|from| sessions.point(from, earlier));
            tracing::debug!(
                session = request.session.as_deref(),
                resume = resume.is_some(),
                fork = point.is_some(),
                shared = point.as_ref().map(|point| point.messages),
                messages = request.messages.len(),
                "answering"
            );
            let forked = if is_new { Origin::Forked } else { Origin::GoneBack };
            let (claude_session, origin) = match (resume, point) {
                (Some(session), _) => {
                    fallbacks = vec![Origin::Fresh];
                    (session, Origin::Resumed)
                }
                (None, Some(point)) => {
                    fallbacks = vec![forked(point.clone()), Origin::Fresh];
                    (new_session(), forked(point))
                }
                (None, None) => (new_session(), Origin::Fresh),
            };
            match start(&claude_session, origin) {
                Ok(started) => process = Some(started),
                Err(message) => {
                    let _ = tx
                        .send(Event::error(message, true))
                        .await;
                }
            }
            claude_session
        }
    };
    if let Some(held) = held.as_deref_mut() {
        // Until this answer is complete, the session isn't known to match anything.
        held.claude_session = None;
    }
    let Some(mut process) = process else {
        return;
    };

    let mut reply = Vec::new();
    let mut outcome = process.stream(&tx, &mut reply).await;
    for origin in fallbacks {
        if process.parser.started || !matches!(outcome, Outcome::Failed { .. }) {
            break;
        }
        if let Origin::Fresh = origin {
            // E.g. the session file is gone.
            tracing::info!("couldn't open the session to go on from: starting fresh");
            if let Some(session) = request.session.as_deref() {
                sessions.forget_points(session);
            }
        } else {
            tokio::time::sleep(FORK_RETRY).await;
        }
        claude_session = new_session();
        outcome = match start(&claude_session, origin) {
            Ok(started) => {
                process = started;
                process.stream(&tx, &mut reply).await
            }
            Err(message) => failed(message),
        };
    }
    let reply = Message {
        role: Role::Assistant,
        content: reply,
    };
    match outcome {
        Outcome::Paused | Outcome::Done => {
            if let (Some(held), Some(conversation)) = (held.as_deref_mut(), &conversation) {
                let mut transcript = fingerprints(&request.messages);
                transcript.push(Fingerprint::of(&reply));
                held.transcript = Arc::new(transcript);
                if let (Some(session), Some(at)) =
                    (request.session.as_deref(), process.parser.last.take())
                {
                    let transcript = Arc::clone(&held.transcript);
                    sessions.add_point(session, &claude_session, transcript, at);
                }
                held.claude_session = Some(claude_session);
                if let Outcome::Paused = outcome {
                    held.waits += 1;
                    let number = held.waits;
                    let calls = reply.tool_uses().map(|(id, _, _)| id.to_owned()).collect();
                    held.waiting = Some(Waiting {
                        process,
                        calls,
                        number,
                    });
                    tokio::spawn(give_up(Arc::clone(conversation), number));
                }
            }
        }
        Outcome::Failed { message, retryable } => {
            tracing::warn!(%message, "claude failed");
            let _ = tx.send(Event::error(message, retryable)).await;
        }
        Outcome::Limited { message, resets_at } => {
            tracing::warn!(%message, resets_at, "the account's usage limit is reached");
            let _ = tx.send(Event::usage_limit(message, resets_at)).await;
        }
        Outcome::CallerLeft => {}
    }
}

fn new_session() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Whether the message is exactly the results of the calls.
fn answers(message: &Message, calls: &[String]) -> bool {
    let mut results: Vec<_> = message.tool_results().map(|(id, _, _)| id).collect();
    let mut calls: Vec<_> = calls.iter().map(String::as_str).collect();
    results.sort_unstable();
    calls.sort_unstable();
    message.role == Role::User
        && message.content.len() == results.len()
        && !results.is_empty()
        && results == calls
}

/// Ends a wait that's still on after the limit; the session then starts fresh.
async fn give_up(conversation: Arc<tokio::sync::Mutex<Conversation>>, number: u64) {
    tokio::time::sleep(WAIT_LIMIT).await;
    let mut held = conversation.lock().await;
    if held
        .waiting
        .as_ref()
        .is_some_and(|waiting| waiting.number == number)
    {
        tracing::debug!("giving up on a wait for tool results");
        held.waiting = None;
        held.claude_session = None;
    }
}

enum Outcome {
    /// The reply calls tools, and `claude` waits for their results.
    Paused,
    Done,
    Failed {
        message: String,
        retryable: bool,
    },
    /// The account's usage limit is reached: Claude Code's words, and when it resets (Unix
    /// seconds) if it said.
    Limited {
        message: String,
        resets_at: Option<u64>,
    },
    CallerLeft,
}

fn failed(message: String) -> Outcome {
    Outcome::Failed {
        message,
        retryable: true,
    }
}

/// What a `claude`'s session starts from.
enum Origin {
    Fresh,
    /// The session itself, as it was left.
    Resumed,
    /// Another conversation's session, which stays as it is.
    Forked(Point),
    /// An earlier point of the conversation itself.
    GoneBack(Point),
}

struct Start {
    claude: PathBuf,
    workdir: PathBuf,
    token: String,
    session: String,
    origin: Origin,
}

impl Start {
    fn spawn(
        &self,
        request: &MessagesRequest,
        input: &str,
        bridge: &Arc<Bridge>,
    ) -> Result<Process, String> {
        let mut command = Command::new(&self.claude);
        command
            .args(["-p", "--output-format", "stream-json", "--verbose"])
            .arg("--include-partial-messages")
            // No built-in tools, other MCP servers, skills or settings: only the request's tools.
            .args(["--tools", "", "--disable-slash-commands"])
            .args(["--setting-sources", ""])
            .args(["--model", &request.model])
            .args([
                match self.origin {
                    Origin::Resumed => "--resume",
                    _ => "--session-id",
                },
                &self.session,
            ])
            .current_dir(&self.workdir)
            .env("CLAUDE_CODE_OAUTH_TOKEN", &self.token)
            .env("MCP_TOOL_TIMEOUT", MCP_TOOL_TIMEOUT)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let endpoint = (!request.tools.is_empty()).then(|| bridge.open(request.tools.clone()));
        match &endpoint {
            Some(endpoint) => {
                command
                    .args(["--mcp-config", &endpoint.config(), "--strict-mcp-config"])
                    .arg(format!("--allowedTools=mcp__{}", mcp::SERVER));
            }
            None => {
                command.arg("--strict-mcp-config");
            }
        }
        if let Origin::Forked(point) | Origin::GoneBack(point) = &self.origin {
            command
                .args(["--resume", &point.claude_session, "--fork-session"])
                .args(["--resume-session-at", &point.at]);
        }
        if let Some(effort) = request.effort {
            command.args(["--effort", effort.as_str()]);
        }
        if let Some(system) = request
            .system
            .as_deref()
            .filter(|system| !system.is_empty())
        {
            command.args(["--system-prompt", system]);
        }

        let mut child = command
            .spawn()
            .map_err(|err| format!("couldn't start Claude Code: {err}"))?;
        // The prompt goes in on stdin, so its length isn't limited by the command line.
        let mut stdin = child.stdin.take().expect("piped");
        let input = input.to_owned();
        tokio::spawn(async move {
            let _ = stdin.write_all(input.as_bytes()).await;
        });
        let mut stderr = child.stderr.take().expect("piped");
        let stderr = tokio::spawn(async move {
            let mut buffer = Vec::new();
            let _ = stderr.read_to_end(&mut buffer).await;
            let text = String::from_utf8_lossy(&buffer).into_owned();
            let start = text.len().saturating_sub(STDERR_TAIL);
            text[text.floor_char_boundary(start)..].trim().to_owned()
        });
        // Read on their own, as the process outlives the request while it waits in tool calls.
        let (lines_tx, lines) = mpsc::unbounded_channel();
        let stdout = child.stdout.take().expect("piped");
        tokio::spawn(async move {
            let mut stdout = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = stdout.next_line().await {
                if let Ok(message) = serde_json::from_str::<Value>(&line)
                    && lines_tx.send(message).is_err()
                {
                    break;
                }
            }
        });
        Ok(Process {
            child,
            lines,
            stderr,
            parser: Parser::default(),
            endpoint,
        })
    }
}

/// A running `claude`.
struct Process {
    /// Killed when dropped.
    child: Child,
    lines: mpsc::UnboundedReceiver<Value>,
    stderr: JoinHandle<String>,
    /// Kept across answers: it knows which messages were streamed.
    parser: Parser,
    endpoint: Option<mcp::Opened>,
}

impl Process {
    /// Sends `claude`'s answer's events, gathering the reply's blocks.
    async fn stream(&mut self, tx: &mpsc::Sender<Event>, reply: &mut Vec<ContentBlock>) -> Outcome {
        loop {
            let line = tokio::select! {
                line = self.lines.recv() => line,
                () = tx.closed() => return Outcome::CallerLeft,
            };
            let Some(line) = line else { break };
            let (events, end) = self.parser.feed(&line);
            for event in events {
                if let (Event::ToolUse { id, name, input }, Some(endpoint)) =
                    (&event, &self.endpoint)
                {
                    endpoint.endpoint.expect(id, name, input);
                }
                gather(reply, &event);
                if tx.send(event).await.is_err() {
                    return Outcome::CallerLeft;
                }
            }
            if let Some(end) = end {
                return end;
            }
        }

        let status = self.child.wait().await.ok();
        let stderr = (&mut self.stderr).await.unwrap_or_default();
        failed(match (stderr.is_empty(), status) {
            (false, _) => format!("Claude Code failed: {stderr}"),
            (true, Some(status)) => format!("Claude Code ended without an answer ({status})"),
            (true, None) => "Claude Code ended without an answer".into(),
        })
    }
}

/// Adds an event to the reply's blocks, as the agent stores them: text and thinking run on until
/// another kind of block comes.
fn gather(reply: &mut Vec<ContentBlock>, event: &Event) {
    match event {
        Event::Text { text } => match reply.last_mut() {
            Some(ContentBlock::Text { text: last }) => last.push_str(text),
            _ => reply.push(ContentBlock::Text { text: text.clone() }),
        },
        Event::Thinking { thinking } => match reply.last_mut() {
            Some(ContentBlock::Thinking { thinking: last }) => last.push_str(thinking),
            _ => reply.push(ContentBlock::Thinking {
                thinking: thinking.clone(),
            }),
        },
        Event::ToolUse { id, name, input } => reply.push(ContentBlock::ToolUse {
            id: id.clone(),
            name: name.clone(),
            input: input.clone(),
        }),
        _ => {}
    }
}

/// Turns `claude`'s stream-json lines into events.
#[derive(Default)]
struct Parser {
    /// The messages that came as deltas (`--include-partial-messages`), by id: their complete
    /// `assistant` lines aren't sent again.
    streamed: HashSet<String>,
    message: Option<String>,
    /// The tool call being written: its id, name and input so far.
    tool: Option<(String, String, String)>,
    tool_uses: usize,
    stop_reason: Option<String>,
    usage: Usage,
    /// This answer's `rate_limit_event` that said a limit refused it: its `rate_limit_info`.
    rejected: Option<Value>,
    /// Whether the session was opened: without that, the model wasn't asked.
    started: bool,
    /// The uuid of the last assistant message, as the session file has it too.
    last: Option<String>,
}

/// Words of Claude Code's usage-limit messages, for a failed result that doesn't name its kind.
const LIMIT_WORDS: [&str; 4] = [
    "usage limit",
    "limit reached",
    "hit your limit",
    "hit your session limit",
];

impl Parser {
    /// The events of a line, and how the answer ended if it did.
    fn feed(&mut self, message: &Value) -> (Vec<Event>, Option<Outcome>) {
        match message["type"].as_str() {
            Some("stream_event") => self.stream_event(&message["event"]),
            Some("system") => {
                self.started |= message["subtype"] == "init";
                (Vec::new(), None)
            }
            Some("assistant") => {
                if let Some(uuid) = message["uuid"].as_str() {
                    self.last = Some(uuid.to_owned());
                }
                (self.assistant(&message["message"], &message["error"]), None)
            }
            Some("rate_limit_event") => {
                let info = &message["rate_limit_info"];
                if info["status"] == "rejected" {
                    self.rejected = Some(info.clone());
                }
                (Vec::new(), None)
            }
            Some("result") => self.finish(message),
            _ => (Vec::new(), None),
        }
    }

    /// Whether a failed result is the account's usage limit, and when it resets (Unix seconds) if
    /// it says. Claude Code types it (`api_error`), and says it in a `rate_limit_event` before the
    /// result; the words on a 429 are the last resort. A 429 without them is a capacity problem,
    /// not a limit.
    fn usage_limit(&self, result: &Value) -> Option<Option<u64>> {
        let typed = result["api_error"] == "usage_limit_reached";
        let text = result["result"].as_str().unwrap_or_default().to_lowercase();
        let worded = result["api_error_status"].as_u64() == Some(429)
            && LIMIT_WORDS.iter().any(|words| text.contains(words));
        if !(typed || worded || self.rejected.is_some()) {
            return None;
        }
        let resets_at = result["api_error_params"]["rate_limit_info"]["resetsAt"]
            .as_f64()
            .or_else(|| self.rejected.as_ref()?["resetsAt"].as_f64());
        Some(resets_at.map(unix_seconds))
    }

    fn stream_event(&mut self, event: &Value) -> (Vec<Event>, Option<Outcome>) {
        match event["type"].as_str() {
            Some("message_start") => {
                let message = &event["message"];
                self.message = message["id"].as_str().map(str::to_owned);
                self.tool_uses = 0;
                self.stop_reason = None;
                let usage = &message["usage"];
                let count = |key: &str| usage[key].as_u64().unwrap_or(0);
                self.usage = Usage {
                    input: count("input_tokens"),
                    output: count("output_tokens"),
                    cache_read: count("cache_read_input_tokens"),
                    cache_write: count("cache_creation_input_tokens"),
                };
            }
            Some("content_block_start") => {
                let block = &event["content_block"];
                if block["type"] == "tool_use" {
                    let field = |key: &str| block[key].as_str().unwrap_or_default().to_owned();
                    self.tool = Some((field("id"), field("name"), String::new()));
                }
            }
            Some("content_block_delta") => {
                let delta = &event["delta"];
                let field = |key: &str| delta[key].as_str().map(str::to_owned);
                let event = match delta["type"].as_str() {
                    Some("text_delta") => field("text").map(|text| Event::Text { text }),
                    Some("thinking_delta") => {
                        field("thinking").map(|thinking| Event::Thinking { thinking })
                    }
                    Some("input_json_delta") => {
                        if let (Some(tool), Some(json)) = (&mut self.tool, field("partial_json")) {
                            tool.2.push_str(&json);
                        }
                        None
                    }
                    _ => None,
                };
                if let Some(event) = event {
                    self.streamed.extend(self.message.clone());
                    return (vec![event], None);
                }
            }
            Some("content_block_stop") => {
                if let Some((id, name, input)) = self.tool.take() {
                    self.streamed.extend(self.message.clone());
                    // Only the request's tools: they're the MCP server's.
                    if let Some(name) = name.strip_prefix(mcp::TOOL_PREFIX) {
                        let input = match input.trim() {
                            "" => json!({}),
                            input => serde_json::from_str(input).unwrap_or_else(|_| json!({})),
                        };
                        self.tool_uses += 1;
                        let name = name.to_owned();
                        return (vec![Event::ToolUse { id, name, input }], None);
                    }
                }
            }
            Some("message_delta") => {
                if let Some(reason) = event["delta"]["stop_reason"].as_str() {
                    self.stop_reason = Some(reason.to_owned());
                }
                if let Some(output) = event["usage"]["output_tokens"].as_u64() {
                    self.usage.output = output;
                }
            }
            // A reply that calls tools ends the answer here; `claude` goes on to call them.
            Some("message_stop")
                if self.stop_reason.as_deref() == Some("tool_use") && self.tool_uses > 0 =>
            {
                self.rejected = None;
                let events = vec![
                    Event::Usage(self.usage),
                    Event::Stop {
                        reason: StopReason::ToolUse,
                    },
                ];
                return (events, Some(Outcome::Paused));
            }
            _ => {}
        }
        (Vec::new(), None)
    }

    /// A complete assistant message (or a part of one). Its text is sent when it didn't come as
    /// deltas. One with an error (e.g. "Not logged in") is left to the result.
    fn assistant(&mut self, message: &Value, error: &Value) -> Vec<Event> {
        let streamed = message["id"]
            .as_str()
            .is_some_and(|id| self.streamed.contains(id));
        if streamed || !error.is_null() {
            return Vec::new();
        }
        let text: String = message["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|block| block["type"] == "text")
            .filter_map(|block| block["text"].as_str())
            .collect();
        if text.is_empty() {
            Vec::new()
        } else {
            vec![Event::Text { text }]
        }
    }

    fn finish(&mut self, result: &Value) -> (Vec<Event>, Option<Outcome>) {
        let limit = self.usage_limit(result);
        // It's this answer's only: the parser lives on with the process.
        self.rejected = None;
        if result["is_error"].as_bool().unwrap_or(false) {
            let message = result["result"]
                .as_str()
                .filter(|message| !message.is_empty())
                .unwrap_or("Claude Code failed")
                .to_owned();
            if let Some(resets_at) = limit {
                return (Vec::new(), Some(Outcome::Limited { message, resets_at }));
            }
            // A refused sign-in won't get better by trying again.
            let status = result["api_error_status"].as_u64();
            let retryable = !matches!(status, Some(401 | 403));
            return (Vec::new(), Some(Outcome::Failed { message, retryable }));
        }
        let stop_reason = self
            .stop_reason
            .as_deref()
            .or(result["stop_reason"].as_str());
        let reason = match stop_reason {
            Some("max_tokens") => StopReason::MaxTokens,
            Some("refusal") => StopReason::Refusal,
            _ => StopReason::EndTurn,
        };
        let events = vec![Event::Usage(self.usage), Event::Stop { reason }];
        (events, Some(Outcome::Done))
    }
}

/// A reset time as Unix seconds: Claude Code gives seconds, but milliseconds are taken too.
fn unix_seconds(at: f64) -> u64 {
    if at > 1e12 {
        (at / 1000.0) as u64
    } else {
        at as u64
    }
}

/// The prompt, so `claude -p` doesn't take it for one of its own commands: it runs a prompt that
/// starts with a built-in's name (e.g. `/compact`) as that command, `--disable-slash-commands`
/// notwithstanding, and the model never sees it. A space in front keeps it a prompt.
fn not_a_command(prompt: String) -> String {
    if prompt.starts_with('/') {
        format!(" {prompt}")
    } else {
        prompt
    }
}

/// A conversation Claude Code hasn't seen, as one prompt: the earlier messages, then the last.
fn render(earlier: &[Message], last: &Message) -> String {
    let intro = "This conversation started elsewhere. Here it is so far, with earlier tool calls \
                 and their results written out as text; call tools only as tools, never by writing \
                 them out. Continue it by answering the last message.";
    write_out(intro, earlier, last)
}

const BRANCH_INTRO: &str = "This is a branch of the conversation above, which goes on elsewhere. Here is \
what the branch adds, starting with any tool calls that weren't finished above, with calls and results \
written out as text; call tools only as tools, never by writing them out. Continue it by answering the \
last message.";
const BACK_INTRO: &str = "Here is how the conversation above went on, starting with any tool calls that \
weren't finished above, with calls and results written out as text; call tools only as tools, never by \
writing them out. Continue it by answering the last message.";

/// What came after the first `held` messages, which the session holds, as one prompt. When those end
/// with tool calls, the fork has no results for them, and Claude Code drops them from the fork's session
/// after its first answer: they're written out again, for the results to belong to something.
fn render_since(intro: &str, earlier: &[Message], last: &Message, held: usize) -> String {
    let (held, new) = earlier.split_at(held);
    let calls: Vec<_> = held
        .last()
        .into_iter()
        .flat_map(|message| &message.content)
        .filter(|block| matches!(block, ContentBlock::ToolUse { .. }))
        .cloned()
        .collect();
    let calls = (!calls.is_empty()).then_some(Message {
        role: Role::Assistant,
        content: calls,
    });
    let new: Vec<_> = calls.into_iter().chain(new.iter().cloned()).collect();
    write_out(intro, &new, last)
}

fn write_out(intro: &str, earlier: &[Message], last: &Message) -> String {
    if earlier.is_empty() && last.tool_results().next().is_none() {
        return prompt(last);
    }
    let mut text = format!("{intro}\n\n<conversation>\n");
    for message in earlier {
        let tag = match message.role {
            Role::User => "user",
            Role::Assistant => "assistant",
        };
        text.push_str(&format!("<{tag}>\n{}</{tag}>\n", blocks_as_text(message)));
    }
    text.push_str("</conversation>\n\n");
    text.push_str(&blocks_as_text(last));
    text
}

/// A user message without tool results as `claude`'s prompt: its text, with a note for each image.
/// The prompt is text, so images reach Claude only in the results of the tools it calls (through
/// the MCP bridge); elsewhere it learns there was one.
fn prompt(message: &Message) -> String {
    message
        .content
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Text { text } => Some(text.clone()),
            ContentBlock::Image { media_type, .. } => Some(image_note(media_type)),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn image_note(media_type: &str) -> String {
    format!("[image ({media_type}): it can't be shown here]")
}

fn blocks_as_text(message: &Message) -> String {
    let mut text = String::new();
    for block in &message.content {
        match block {
            ContentBlock::Text { text: part } => {
                text.push_str(part);
                text.push('\n');
            }
            ContentBlock::Image { media_type, .. } => {
                text.push_str(&image_note(media_type));
                text.push('\n');
            }
            ContentBlock::ToolUse { id, name, input } => {
                text.push_str(&format!(
                    "<tool_call id=\"{id}\" name=\"{name}\">{input}</tool_call>\n"
                ));
            }
            ContentBlock::ToolResult {
                tool_use_id,
                content,
                is_error,
            } => {
                let error = if *is_error { " error=\"true\"" } else { "" };
                let output: Vec<_> = content
                    .iter()
                    .filter_map(|block| match block {
                        ContentBlock::Text { text } => Some(text.clone()),
                        ContentBlock::Image { media_type, .. } => Some(image_note(media_type)),
                        _ => None,
                    })
                    .collect();
                text.push_str(&format!(
                    "<tool_result id=\"{tool_use_id}\"{error}>\n{}\n</tool_result>\n",
                    output.join("\n")
                ));
            }
            ContentBlock::Thinking { .. } | ContentBlock::Unknown => {}
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> Event {
        Event::Text { text: text.into() }
    }

    fn feed_all(parser: &mut Parser, lines: &[Value]) -> (Vec<Event>, Option<Outcome>) {
        let mut events = Vec::new();
        for line in lines {
            let (more, end) = parser.feed(line);
            events.extend(more);
            if end.is_some() {
                return (events, end);
            }
        }
        (events, None)
    }

    fn delta(delta: Value) -> Value {
        json!({"type": "stream_event", "event": {"type": "content_block_delta", "delta": delta}})
    }

    fn start(id: &str) -> Value {
        json!({"type": "stream_event", "event": {"type": "message_start", "message": {"id": id, "usage": {"input_tokens": 3, "cache_read_input_tokens": 1}}}})
    }

    #[test]
    fn streams_deltas_and_finishes() {
        let mut parser = Parser::default();
        let (events, end) = feed_all(
            &mut parser,
            &[
                json!({"type": "system", "subtype": "init"}),
                start("m1"),
                delta(json!({"type": "thinking_delta", "thinking": "hm"})),
                delta(json!({"type": "text_delta", "text": "Hel"})),
                delta(json!({"type": "text_delta", "text": "lo"})),
                json!({"type": "stream_event", "event": {"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 2}}}),
                json!({"type": "assistant", "message": {"id": "m1", "content": [{"type": "thinking", "thinking": "hm"}, {"type": "text", "text": "Hello"}]}}),
                json!({"type": "result", "is_error": false}),
            ],
        );
        assert_eq!(
            events,
            [
                Event::Thinking {
                    thinking: "hm".into()
                },
                text("Hel"),
                text("lo"),
                Event::Usage(Usage {
                    input: 3,
                    output: 2,
                    cache_read: 1,
                    cache_write: 0
                }),
                Event::Stop {
                    reason: StopReason::EndTurn
                },
            ]
        );
        assert!(matches!(end, Some(Outcome::Done)));
    }

    #[test]
    fn pauses_at_tool_calls() {
        let mut parser = Parser::default();
        let block_start = |id: &str, name: &str| {
            json!({"type": "stream_event", "event": {"type": "content_block_start", "content_block": {"type": "tool_use", "id": id, "name": name, "input": {}}}})
        };
        let block_stop = json!({"type": "stream_event", "event": {"type": "content_block_stop"}});
        let (events, end) = feed_all(
            &mut parser,
            &[
                start("m1"),
                delta(json!({"type": "text_delta", "text": "Looking."})),
                block_stop.clone(),
                block_start("t1", "mcp__agent__shell"),
                delta(json!({"type": "input_json_delta", "partial_json": "{\"command\":"})),
                delta(json!({"type": "input_json_delta", "partial_json": " \"ls\"}"})),
                block_stop.clone(),
                block_start("t2", "mcp__agent__vm_list"),
                block_stop,
                json!({"type": "stream_event", "event": {"type": "message_delta", "delta": {"stop_reason": "tool_use"}}}),
                json!({"type": "stream_event", "event": {"type": "message_stop"}}),
            ],
        );
        assert_eq!(events[0], text("Looking."));
        assert_eq!(
            events[1],
            Event::ToolUse {
                id: "t1".into(),
                name: "shell".into(),
                input: json!({"command": "ls"})
            }
        );
        assert_eq!(
            events[2],
            Event::ToolUse {
                id: "t2".into(),
                name: "vm_list".into(),
                input: json!({})
            }
        );
        assert_eq!(
            events.last(),
            Some(&Event::Stop {
                reason: StopReason::ToolUse
            })
        );
        assert!(matches!(end, Some(Outcome::Paused)));

        // The complete message, after the answer ended, isn't sent again.
        let late = json!({"type": "assistant", "message": {"id": "m1", "content": [{"type": "text", "text": "Looking."}]}});
        assert!(parser.feed(&late).0.is_empty());
    }

    #[test]
    fn sends_whole_messages_that_didnt_stream() {
        let mut parser = Parser::default();
        let message = json!({"type": "assistant", "message": {"id": "m", "content": [{"type": "text", "text": "Hi"}]}});
        assert_eq!(parser.feed(&message).0, [text("Hi")]);
    }

    #[test]
    fn reports_errors_from_the_result() {
        let mut parser = Parser::default();
        let error = "Failed to authenticate. API Error: 401 OAuth access token is invalid.";
        let (events, end) = feed_all(
            &mut parser,
            &[
                json!({"type": "assistant", "error": "authentication_failed", "message": {"content": [{"type": "text", "text": error}]}}),
                json!({"type": "result", "is_error": true, "result": error, "api_error_status": 401}),
            ],
        );
        assert!(events.is_empty());
        assert!(matches!(
            end,
            Some(Outcome::Failed { ref message, retryable: false }) if message == error
        ));
    }

    #[test]
    fn tells_usage_limits_from_other_errors() {
        // Typed, with the reset time in the result.
        let mut parser = Parser::default();
        let (_, end) = parser.feed(&json!({"type": "result", "is_error": true, "result": "You've hit your limit · resets 7pm", "api_error_status": 429, "api_error": "usage_limit_reached", "api_error_params": {"rate_limit_info": {"status": "rejected", "resetsAt": 1_765_390_800, "rateLimitType": "five_hour"}}}));
        assert!(matches!(
            end,
            Some(Outcome::Limited { ref message, resets_at: Some(1_765_390_800) }) if message.starts_with("You've hit")
        ));

        // From a rejected rate_limit_event (in ms), with an untyped result.
        let mut parser = Parser::default();
        parser.feed(&json!({"type": "rate_limit_event", "rate_limit_info": {"status": "rejected", "resetsAt": 1_765_390_800_000u64}}));
        let (_, end) = parser.feed(&json!({"type": "result", "is_error": true, "result": "x"}));
        assert!(matches!(
            end,
            Some(Outcome::Limited {
                resets_at: Some(1_765_390_800),
                ..
            })
        ));

        // Worded only, no reset time.
        let mut parser = Parser::default();
        let (_, end) = parser.feed(&json!({"type": "result", "is_error": true, "result": "Claude AI usage limit reached", "api_error_status": 429}));
        assert!(matches!(
            end,
            Some(Outcome::Limited {
                resets_at: None,
                ..
            })
        ));

        // A capacity 429 isn't a usage limit.
        let mut parser = Parser::default();
        let (_, end) = parser.feed(&json!({"type": "result", "is_error": true, "result": "API Error: Request rejected (429) · this may be a temporary capacity issue.", "api_error_status": 429}));
        assert!(matches!(
            end,
            Some(Outcome::Failed {
                retryable: true,
                ..
            })
        ));

        // A warning that let the answer through counts for nothing, then or later.
        let mut parser = Parser::default();
        parser.feed(&json!({"type": "rate_limit_event", "rate_limit_info": {"status": "allowed_warning"}}));
        parser.feed(&json!({"type": "rate_limit_event", "rate_limit_info": {"status": "rejected"}}));
        let (_, end) = parser.feed(&json!({"type": "result", "is_error": false}));
        assert!(matches!(end, Some(Outcome::Done)));
        let (_, end) = parser.feed(&json!({"type": "result", "is_error": true, "result": "boom"}));
        assert!(matches!(end, Some(Outcome::Failed { .. })));
    }

    fn message(role: Role, content: Value) -> Message {
        serde_json::from_value(json!({"role": role, "content": content})).unwrap()
    }

    #[test]
    fn writes_out_earlier_messages() {
        let user = |text: &str| message(Role::User, json!([{"type": "text", "text": text}]));
        assert_eq!(render(&[], &user("hi")), "hi");
        let call = message(
            Role::Assistant,
            json!([{"type": "text", "text": "b"}, {"type": "tool_use", "id": "t1", "name": "shell", "input": {"command": "ls"}}]),
        );
        let result = message(
            Role::User,
            json!([{"type": "tool_result", "tool_use_id": "t1", "content": [{"type": "text", "text": "x"}], "is_error": true}]),
        );
        let text = render(&[user("a"), call], &result);
        assert!(text.contains(
            "<assistant>\nb\n<tool_call id=\"t1\" name=\"shell\">{\"command\":\"ls\"}</tool_call>\n</assistant>"
        ));
        assert!(text.ends_with(
            "</conversation>\n\n<tool_result id=\"t1\" error=\"true\">\nx\n</tool_result>\n"
        ));
    }

    #[test]
    fn notes_images_it_cant_pass_on() {
        let image = json!({"type": "image", "media_type": "image/png", "data": "iVBORw0KGgo="});
        let only_image = message(Role::User, json!([image]));
        assert_eq!(
            render(&[], &only_image),
            "[image (image/png): it can't be shown here]"
        );
        let with_text = message(
            Role::User,
            json!([{"type": "text", "text": "what's this?"}, image]),
        );
        assert_eq!(
            prompt(&with_text),
            "what's this?\n\n[image (image/png): it can't be shown here]"
        );
        let call = message(
            Role::Assistant,
            json!([{"type": "tool_use", "id": "t1", "name": "screenshot", "input": {}}]),
        );
        let result = message(
            Role::User,
            json!([{"type": "tool_result", "tool_use_id": "t1", "content": [{"type": "text", "text": "a shot"}, image]}]),
        );
        let text = render(&[with_text, call], &result);
        assert!(text.contains(
            "<user>\nwhat's this?\n[image (image/png): it can't be shown here]\n</user>"
        ));
        assert!(text.ends_with(
            "<tool_result id=\"t1\">\na shot\n[image (image/png): it can't be shown here]\n</tool_result>\n"
        ));
    }

    #[test]
    fn knows_the_results_of_calls() {
        let calls = ["t1".to_owned(), "t2".to_owned()];
        let result = |id: &str| json!({"type": "tool_result", "tool_use_id": id, "content": []});
        assert!(answers(
            &message(Role::User, json!([result("t2"), result("t1")])),
            &calls
        ));
        assert!(!answers(&message(Role::User, json!([result("t1")])), &calls));
        let with_text = json!([result("t1"), result("t2"), {"type": "text", "text": "and"}]);
        assert!(!answers(&message(Role::User, with_text), &calls));
    }

    #[test]
    fn keeps_prompts_from_being_commands() {
        assert_eq!(not_a_command("/compact".into()), " /compact");
        assert_eq!(not_a_command("/etc/hosts is wrong".into()), " /etc/hosts is wrong");
        assert_eq!(not_a_command("fix /etc/hosts".into()), "fix /etc/hosts");
    }
}
