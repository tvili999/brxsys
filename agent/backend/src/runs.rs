//! Runs: one turn of a session, answered by its provider. A run lives in the backend, not in the
//! request that started it, so it goes on when the page closes, and reopening the session attaches
//! to it again. Runs are kept in memory: a restart cuts them off, keeping what was stored.
//!
//! A run is a loop: the provider answers, and when its reply calls tools, they run and the provider
//! is asked again with their results, until it replies without calling any. Each reply and each
//! round of results is stored as a message as soon as it's complete.
//!
//! A call that needs the user's approval (see `Toolset::approval`) waits for it. Declining one, or
//! not answering in time, gives it an error result and skips the reply's later calls, so the model
//! hears about it before it goes on. The user may decline with a message, which is stored after the
//! results as theirs.
//!
//! A run may compact the session instead of answering (see `compact.rs`): the model sees the
//! conversation from the last summary on. A run that answers compacts it by itself before a
//! request when the context is nearly full, and goes on from the summary.
//!
//! Each reply is stored with the tokens it took, as the provider reports them, and that's what
//! the session's context size comes from (see `sessions::ContextSize`); and with what answered it
//! (see `providers::ServedBy`).
//!
//! On an auto model, each request goes to the route of a tier, by the session's phase, and a
//! round's calls that edit a file move it on to implementing (see `router.rs`).
//!
//! A subagent's run (a session with a parent, see `agents.rs`) tells its parent's run how it goes,
//! as `subagent` events for the parent's page. Stopping a run stops the runs of its session's
//! subagents, also of those an earlier run started. A run that ends by itself (finished, failed or
//! at its round limit) leaves them going: the session's later runs hear of them and can wait for
//! them, and in between the session list tells the page how they are. One that knows its parent's
//! conversation asks as its parent (see `side_job.rs`).
//!
//! A session that works in branches folds its finished work before a run answers (see `fold.rs`).
//!
//! A stopped run gives up the tool call it was waiting for, and tells the call's package that it's
//! cancelled (see `Tools::give_up`), so that e.g. a command in a shell ends too.

mod compact;
mod fold;
mod side_job;
mod trunk;

pub use fold::forget as forget_open_work;
pub use side_job::{SideJob, Who};
pub use trunk::{At, Trunk};

pub use compact::{MARKER as COMPACTION, has_news, is_compaction};

use compact::Trigger;

use std::{
    collections::{BTreeMap, HashMap},
    convert::Infallible,
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use axum::response::{
    IntoResponse,
    sse::{Event as SseEvent, KeepAlive, Sse},
};
use brxsys_provider_api::{
    ContentBlock, Effort, Event, Message as ProviderMessage, MessagesRequest, Role, StopReason,
    Usage,
};
use futures_util::{Stream, StreamExt, stream};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tokio::{
    sync::{broadcast, oneshot, watch},
    task::AbortHandle,
};

use crate::{
    AppState, attachments,
    images::{Block, Loader},
    providers::{Providers, ServedBy},
    router::{Routing, Tier},
    sessions::{self, ContextChange, ContextSize, Message},
    tools::{self, Kit, Tools, Toolset},
    uis, user,
    voice::News,
};

const SYSTEM_PROMPT: &str = "You are the brxsys agent: an assistant running as a package on the \
user's brxsys system, a self-hosted platform that runs apps as packages. Use your tools to do what \
the user asks, and tell the user what you did. Answer in Markdown. ```mermaid code blocks are \
drawn as diagrams in the chat.

Your own tools work on files in the shared folder, /shared: every package on the system can reach \
it, and its files outlive them. The VMs don't see it. Packages on the system give you more tools.

To show the user an image (a screenshot, a design export, a chart), upload it to the system's file \
store and put `![description](/api/files/<id>)` in your reply: the chat shows it there. That's \
for showing images to the user. To look at an image yourself (e.g. a screenshot, to check how a \
page looks), read it: shared_read_file for a file in /shared, files_view for one in the file \
store, and environment_read_file for one in an environment, such as a VM. Upload a file in /shared \
with shared_share_file, which answers with the id and the Markdown. Upload a file in a VM with \
`curl --data-binary @shot.png -H 'Content-Type: image/png' \
-H \"Authorization: Bearer $BRX_API_KEY\" \"$BRX_URL/api/files?filename=shot.png\"`, which \
answers with its id, as with the other brx APIs never printing the key.

Files the user attaches to a message arrive as file ids, in `[Attached file: ...]` lines (images \
you also see). files_view looks at one. To work on one, get it where it can be edited: \
shared_save_file saves it to /shared, and in a VM `curl -H \"Authorization: Bearer $BRX_API_KEY\" \
-o <name> \"$BRX_URL/api/files/<id>\"` downloads it (never printing the key). A changed file goes \
back with shared_share_file or a curl upload as above: link it in your reply. The file store \
takes files up to 200 MB; the chat opens a linked file (a video, a PDF, a document) in a viewer.

The calls in one reply run one after another, in the order you write them, so a later call can \
use what an earlier one did.

Some calls need the user's approval before they run: set the call's `approval` field to say why, \
and the call waits for their answer. The rules below say which calls need it, also when the user \
asked for exactly that call: asking isn't approving. When the user declines a call, don't do the \
same another way: ask them what they want.";

/// What a subagent's system prompt adds, with its parent's id for `{parent}`.
const SUBAGENT: &str = "You are a subagent of session {parent}: that session's agent started you \
to do one job for it, given in your first message. Do exactly that job, nothing more. You can't \
ask the user anything, and nobody answers questions in your replies: when something is unclear, \
make a sensible choice and say which in your report. Where the rules here say to ask the user, say \
so in your report instead. Your last message is your report to the session that started you: it \
sees only that, not your tool calls, so make it complete on its own, and to the point.";

/// When the model asks for approval, by the session's setting; added to the system prompt.
const NORMAL: &str = "Approvals are normal in this session: set `approval` on calls that delete or \
overwrite data, are hard to undo, or change systems beyond the one you work in, such as a remote \
database. Leave it out for everything else.";
const RELAXED: &str = "Approvals are relaxed in this session: work freely inside the VMs and the \
shared folder, deleting and overwriting files included. Set `approval` only on calls that reach \
beyond them and can't be undone, such as changing a remote database or another server, sending \
messages, or spending money.";

/// How readily the model asks for approval before a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Approvals {
    #[default]
    Normal,
    Relaxed,
}

impl Approvals {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "normal" => Some(Self::Normal),
            "relaxed" => Some(Self::Relaxed),
            _ => None,
        }
    }

    /// The system prompt, with what it says about skills, for a subagent (of `parent`) what it's
    /// there for, and the session's id and its user's name (when the agent knows it).
    fn system_prompt(
        self,
        skills: &str,
        parent: Option<i64>,
        session: i64,
        username: Option<&str>,
    ) -> String {
        let rules = match self {
            Self::Normal => NORMAL,
            Self::Relaxed => RELAXED,
        };
        let subagent = parent
            .map(|parent| format!("\n\n{}", SUBAGENT.replace("{parent}", &parent.to_string())))
            .unwrap_or_default();
        let whose = match username {
            Some(username) => format!(
                "You're working for the user `{username}` (their username on the system), in \
                 session {session} of the agent."
            ),
            None => format!("You're in session {session} of the agent."),
        };
        format!("{SYSTEM_PROMPT} {rules}{subagent}\n\n{whose}\n\n{skills}")
    }
}

/// How many times a run asks the provider again with tool results before it gives up.
const MAX_ROUNDS: usize = 200;
/// The same for a subagent's run, which nobody can tell to go on: subagents are for long research.
const MAX_SUBAGENT_ROUNDS: usize = 300;
/// How many times a run tries to compact by itself after failing to: then it goes on without, so
/// a summary that keeps failing doesn't cost a request every round.
const MAX_AUTO_FAILURES: usize = 3;

/// How many rounds of tool calls a run gets: more for a subagent, a run with a parent session.
fn max_rounds(parent: Option<i64>) -> usize {
    if parent.is_some() {
        MAX_SUBAGENT_ROUNDS
    } else {
        MAX_ROUNDS
    }
}

/// How long a call waits for the user's approval; then it counts as declined.
const APPROVAL_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// The results of calls that didn't get the user's approval.
const DECLINED: &str = "The user declined this call.";
const DECLINED_WITH_MESSAGE: &str =
    "The user declined this call, and said what to do instead in their next message.";
const NOT_ANSWERED: &str = "The user didn't answer within 10 minutes, so this call didn't run.";
const SKIPPED: &str = "This call didn't run, as the user declined an earlier one.";
/// How long [`Runs::end_subagents`] waits for the subagents it stops to end.
const SUBAGENTS_END_TIMEOUT: Duration = Duration::from_secs(10);
/// What a subagent's latest tool call is cut to, for its parent's page.
const MAX_ACTIVITY_CHARS: usize = 200;

pub struct Runs {
    active: Mutex<HashMap<i64, Arc<Run>>>,
    /// Counts the runs that started: each one's number.
    started: AtomicU64,
    /// Counts the runs that ended, for whoever waits for one to (see [`Runs::ended`]).
    ended: watch::Sender<u64>,
    /// Held while a subagent is started, so two starts don't both fit in the last free place.
    pub subagent_starts: tokio::sync::Mutex<()>,
    /// Held while a queued message is sent, so it's sent once, and in its turn (see `queue.rs`).
    pub queue: tokio::sync::Mutex<()>,
    /// What writes the notes for folding, by session (see `fold.rs`).
    folding: Mutex<HashMap<i64, AbortHandle>>,
    /// The voice conversations beside the sessions (see `voice.rs`).
    pub voices: crate::voice::Voices,
}

/// What a session's run is doing, for the voice model.
pub struct Doing {
    /// The latest tool call, in one line.
    pub activity: Option<String>,
    /// The text of the reply it's writing, so far.
    pub reply: String,
}

impl Default for Runs {
    fn default() -> Self {
        Self {
            active: Mutex::default(),
            started: AtomicU64::new(0),
            ended: watch::Sender::new(0),
            subagent_starts: tokio::sync::Mutex::new(()),
            queue: tokio::sync::Mutex::new(()),
            folding: Mutex::default(),
            voices: Default::default(),
        }
    }
}

/// What a run asks its model with, the same in all its requests. A request that begins as the run's
/// do, with the same of this, is read from the provider's cache.
pub struct Setup {
    pub provider: String,
    pub model: String,
    pub system: String,
    pub toolset: Toolset,
    /// Whether the session works in branches: its tools can start side jobs.
    pub branches: bool,
    /// Of the model, as its provider says it is: how many tokens its context holds, whether it sees
    /// images, and the efforts it takes (`None` when the provider didn't answer).
    window: Option<u64>,
    pub vision: bool,
    pub efforts: Option<Vec<Effort>>,
}

impl Setup {
    /// Looks up what a run that asks as `who` has now.
    async fn new(
        context: &Context,
        who: Who,
        user: i64,
        provider: &str,
        model: &str,
    ) -> Self {
        let Who { session, parent, branches, folds, approvals } = who;
        let kit = match parent {
            Some(_) => Kit::Subagent,
            None => Kit::Session { branches, folds },
        };
        let (toolset, answers) = tokio::join!(
            context.tools.discover(kit),
            context.providers.model(provider, model),
        );
        let skills = context
            .tools
            .skills()
            .prompt(&toolset.package_skills())
            .await;
        // Whose session it is, as the proxy last named them (see `user.rs`), e.g. for the `user`
        // of a notification: a VM's key has no user of its own.
        let username = user::username_of(&context.db, user)
            .await
            .inspect_err(|err| tracing::warn!(?err, "couldn't read the user's name"))
            .ok()
            .flatten();
        Self {
            provider: provider.to_owned(),
            model: model.to_owned(),
            system: approvals.system_prompt(&skills, parent, session, username.as_deref()),
            toolset,
            branches,
            window: answers.as_ref().and_then(|model| model.context_window),
            vision: answers.as_ref().is_some_and(|model| model.vision),
            efforts: answers.map(|model| model.efforts),
        }
    }
}

struct Run {
    session: i64,
    /// Tells it from the session's other runs.
    number: u64,
    /// What it asks its model with, once that's looked up; never for one that only compacts.
    setup: OnceLock<Arc<Setup>>,
    /// The session that started this one, for a subagent.
    parent: Option<i64>,
    /// It's a side job: the tools that subagents don't have are refused.
    side_job: bool,
    /// Where the parent's run is found.
    runs: Weak<Runs>,
    /// Where the run is, for a page that attaches mid-run. Events are sent while it's locked, so a
    /// page that copies it and subscribes in one go misses nothing and gets nothing twice.
    progress: Mutex<Progress>,
    events: broadcast::Sender<RunEvent>,
    stopped: watch::Sender<bool>,
    /// It can't start subagents any more (see [`Runs::end_subagents`]).
    subagents_over: AtomicBool,
    /// Where the user's answer goes, for the call that waits for it.
    answer: Mutex<Option<(String, oneshot::Sender<Decision>)>>,
}

#[derive(Default)]
struct Progress {
    /// The run compacts the session rather than answering.
    compacting: bool,
    /// The messages the run stored, starting with the user's that started it: a page that opened
    /// the session before they were stored hasn't loaded them.
    stored: Vec<Arc<Message>>,
    /// The reply so far.
    reply: Vec<ContentBlock>,
    /// The call that waits for the user's approval, and why it needs it.
    approval: Option<(String, String)>,
    /// The call that runs now.
    running: Option<String>,
    /// The results of the reply's calls that finished, until they're stored.
    results: Vec<(String, Vec<Block>, bool)>,
    /// How full the session's context is, once the run has changed it.
    context: Option<ContextSize>,
    /// Why the run's last compaction by itself failed, until one succeeds.
    auto_failed: Option<String>,
    /// The run folded the session's work.
    folded: Option<i64>,
    /// How many tool calls the run's replies made, and the latest in one line: what a subagent
    /// tells its parent.
    tool_calls: usize,
    activity: Option<String>,
    /// The latest state of each subagent that told the run how it goes, for a page that attaches
    /// mid-run.
    subagents: BTreeMap<i64, Subagent>,
}

/// A subagent's state, as its parent's run tells the page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Subagent {
    /// The subagent's session.
    pub id: i64,
    /// `running`, `waiting_for_approval`, `done`, `failed` or `stopped`.
    pub status: &'static str,
    /// How many tool calls its run made.
    pub tool_calls: usize,
    /// Its latest tool call, in one line.
    pub activity: Option<String>,
}

/// The user's answer to a call that waits for approval.
pub enum Decision {
    Approve,
    /// With what to do instead, which is stored as the user's message.
    Decline { message: Option<String> },
}

/// What a page following a run gets, as server-sent events.
#[derive(Clone, Debug)]
pub enum RunEvent {
    /// The run compacts the session; the first event of such a run. It ends with the stored
    /// summary, or an error. A run that answers sends it too when it compacts by itself, followed
    /// by the stored summary and `Compacted`.
    Compacting,
    /// A compaction by itself is over: the run answers again. With why it failed, if it did; the
    /// run then goes on as it was, and tries again before its next request (a few times at most,
    /// see `MAX_AUTO_FAILURES`).
    Compacted { error: Option<String> },
    Text(String),
    Thinking(String),
    /// A complete tool call of the reply. It runs once the reply is stored.
    ToolUse { id: String, name: String, input: Value },
    /// A call waits for the user's approval, with the model's reason (it may be empty).
    Approval { id: String, reason: String },
    /// It no longer waits: answered, timed out, or the run was stopped.
    Answered { id: String },
    /// A call starts running; the calls after it wait their turn.
    ToolStart { id: String },
    /// A call's result, as soon as it has one (also when it didn't run). They're all stored
    /// together when the reply's calls are done.
    /// Images in it are references to the file store, as they're stored.
    ToolResult { id: String, content: Vec<Block>, is_error: bool },
    /// A stored message: the user's at the start, then each reply and each round of tool results.
    Message(Arc<Message>),
    /// How full the session's context is now, after a stored message changed it: a reply that
    /// reported its usage, or a summary (which clears it).
    Usage(ContextSize),
    /// The run folded the work before its message, as the session's fold of this number.
    Folded { number: i64 },
    /// One of the session's subagents changed: it started, called a tool, waits for an approval or
    /// got one, or ended. An earlier run may have started it.
    Subagent(Subagent),
    Error(String),
    /// The session's next queued message started a run of its own, which a page follows next.
    /// Right before `Done`.
    Next,
    /// The last one.
    Done,
}

impl RunEvent {
    fn sse(&self) -> SseEvent {
        let (name, data) = match self {
            Self::Compacting => ("compacting", json!({})),
            Self::Compacted { error } => ("compacted", json!({ "error": error })),
            Self::Text(text) => ("text", json!({ "text": text })),
            Self::Thinking(thinking) => ("thinking", json!({ "thinking": thinking })),
            Self::ToolUse { id, name, input } => (
                "tool_use",
                json!({ "id": id, "name": name, "input": input }),
            ),
            Self::Approval { id, reason } => ("approval", json!({ "id": id, "reason": reason })),
            Self::Answered { id } => ("answered", json!({ "id": id })),
            Self::ToolStart { id } => ("tool_start", json!({ "id": id })),
            Self::ToolResult { id, content, is_error } => (
                "tool_result",
                json!({ "id": id, "content": content, "is_error": is_error }),
            ),
            Self::Message(message) => ("message", json!({ "message": &**message })),
            Self::Usage(size) => ("usage", json!(size)),
            Self::Folded { number } => ("folded", json!({ "number": number })),
            Self::Subagent(state) => ("subagent", json!(state)),
            Self::Error(message) => ("error", json!({ "message": message })),
            Self::Next => ("next", json!({})),
            Self::Done => ("done", json!({})),
        };
        SseEvent::default().event(name).data(data.to_string())
    }
}

/// What a run answers.
pub struct Request {
    pub session: i64,
    /// The session that started this one, for a subagent.
    pub parent: Option<i64>,
    /// It's a subagent that knows its parent's conversation (see `side_job.rs`).
    pub side_job: bool,
    /// As whom it asks its model.
    pub who: Who,
    /// What it asks its model with, when that's known already: a new side job's is its parent's.
    pub setup: Option<Arc<Setup>>,
    /// Whose session it is; tools get it.
    pub user: i64,
    /// Nobody is there to answer what the reply asks: the message it answers isn't the user's own.
    pub unattended: bool,
    pub provider: String,
    pub model: String,
    pub effort: Option<Effort>,
    /// The conversation: for a reply, ending with the user's new message.
    pub messages: Vec<Message>,
    pub kind: Kind,
}

/// What a run does.
#[derive(Clone, Debug)]
pub enum Kind {
    /// Answers the user's new message.
    Reply,
    /// Compacts the session, optionally with the user's instructions for the summary.
    Compact { instructions: Option<String> },
}

/// What a run needs from the app.
#[derive(Clone)]
pub struct Context {
    pub db: SqlitePool,
    pub providers: Providers,
    pub tools: Tools,
    /// For tools that start runs themselves (subagents).
    pub runs: Arc<Runs>,
}

impl Runs {
    /// Counts the runs that ended: it changes whenever one does, after its ending is kept and it's
    /// no longer running.
    pub fn ended(&self) -> watch::Receiver<u64> {
        self.ended.subscribe()
    }

    /// How many subagents run now: those of `parent`, or all.
    pub fn running_subagents(&self, parent: Option<i64>) -> usize {
        let active = self.active.lock().unwrap();
        active
            .values()
            .filter(|run| run.parent.is_some() && (parent.is_none() || run.parent == parent))
            .count()
    }

    pub fn is_running(&self, session: i64) -> bool {
        self.active.lock().unwrap().contains_key(&session)
    }

    /// The number of the session's run; `None` without one.
    pub fn number(&self, session: i64) -> Option<u64> {
        self.active.lock().unwrap().get(&session).map(|run| run.number)
    }

    /// Whether the session's run waits for the user to approve a call.
    pub fn is_waiting(&self, session: i64) -> bool {
        let run = self.active.lock().unwrap().get(&session).cloned();
        run.is_some_and(|run| run.progress.lock().unwrap().approval.is_some())
    }

    /// What the session's run is doing now; `None` without one.
    pub fn doing(&self, session: i64) -> Option<Doing> {
        let run = self.active.lock().unwrap().get(&session).cloned()?;
        let progress = run.progress.lock().unwrap();
        let texts: Vec<_> = progress
            .reply
            .iter()
            .filter_map(|block| match block {
                ContentBlock::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        Some(Doing {
            activity: progress.activity.clone(),
            reply: texts.join("\n\n"),
        })
    }

    /// Answers the call that waits for approval; false when that call doesn't wait.
    pub fn decide(&self, session: i64, call: &str, decision: Decision) -> bool {
        let Some(run) = self.active.lock().unwrap().get(&session).cloned() else {
            return false;
        };
        let mut answer = run.answer.lock().unwrap();
        match answer.take() {
            Some((id, sender)) if id == call => sender.send(decision).is_ok(),
            other => {
                *answer = other;
                false
            }
        }
    }

    /// Starts a run unless the session has one. Its events follow `first`.
    pub fn start(
        self: &Arc<Self>,
        context: Context,
        request: Request,
        first: RunEvent,
    ) -> Option<impl Stream<Item = Result<SseEvent, Infallible>> + use<>> {
        let mut active = self.active.lock().unwrap();
        if active.contains_key(&request.session) {
            return None;
        }
        // Subscribed before the run starts, so the starting page sees all of it.
        let (events, receiver) = broadcast::channel(1024);
        let run = Arc::new(Run {
            session: request.session,
            number: self.started.fetch_add(1, Ordering::Relaxed),
            setup: OnceLock::new(),
            parent: request.parent,
            side_job: request.side_job,
            runs: Arc::downgrade(self),
            // Known from the start, so a page attaching at once sees it.
            progress: Mutex::new(Progress {
                compacting: matches!(request.kind, Kind::Compact { .. }),
                stored: match &first {
                    RunEvent::Message(message) => vec![Arc::clone(message)],
                    _ => Vec::new(),
                },
                ..Progress::default()
            }),
            events,
            stopped: watch::Sender::new(false),
            subagents_over: AtomicBool::new(false),
            answer: Mutex::default(),
        });
        active.insert(request.session, Arc::clone(&run));
        drop(active);
        self.stop_folding(request.session);
        run.tell_parent(None);

        let runs = Arc::clone(self);
        tokio::spawn(async move {
            let session = request.session;
            sessions::record_start(&context.db, session).await;
            let answers = matches!(request.kind, Kind::Reply);
            let (user, effort) = (request.user, request.effort);
            let last_ui = uis::newest(&context.db).await;
            let end = run.answer(&context, request).await;
            // Kept before the run is let go, so whoever sees it isn't running sees how it ended,
            // and whether the session now waits for the user to answer a UI it showed.
            sessions::record_end(&context.db, session, &end).await;
            if answers && end == Outcome::EndTurn {
                uis::wait(&context.db, session, last_ui, &run.said()).await;
            }
            // One it was starting while it was stopped goes too. Before the run is let go, so the
            // next run's aren't taken for its own.
            if *run.stopped.borrow() {
                runs.stop_subagents(session);
            }
            runs.active.lock().unwrap().remove(&session);
            runs.ended.send_modify(|count| *count += 1);
            run.tell_parent(Some(&end));
            if answers {
                run.tell_voice(&context, user, &end).await;
            }
            // A finished turn sends on what the user queued meanwhile. One that was stopped or
            // failed leaves it to them. Started before `Done`, so a page that follows the run on
            // finds the next one.
            if end == Outcome::EndTurn
                && crate::queue::drain(&AppState::from(context.clone()), session).await.is_some()
            {
                let _ = run.events.send(RunEvent::Next);
            }
            let _ = run.events.send(RunEvent::Done);
            // Only a run that answers looked its setup up.
            if let Some(setup) = run.setup.get().filter(|setup| setup.branches)
                && run.parent.is_none()
                && end.error().is_none()
            {
                runs.prepare_fold(context, session, user, Arc::clone(setup), effort);
            }
        });
        Some(follow(vec![first], receiver))
    }

    /// The session's run from where it is: the messages it stored (from the one that started it),
    /// the reply so far and the call that waits for approval, then the rest. Just `done` when it has none.
    pub fn attach(&self, session: i64) -> impl Stream<Item = Result<SseEvent, Infallible>> + use<> {
        let run = self.active.lock().unwrap().get(&session).cloned();
        let Some(run) = run else {
            return follow(vec![RunEvent::Done], broadcast::channel(1).1);
        };
        let progress = run.progress.lock().unwrap();
        let receiver = run.events.subscribe();
        let mut catch_up: Vec<_> = progress
            .compacting
            .then_some(RunEvent::Compacting)
            .into_iter()
            .collect();
        // Before the reply so far, which comes after the last of them.
        catch_up.extend(progress.stored.iter().cloned().map(RunEvent::Message));
        catch_up.extend(progress.reply.iter().filter_map(|block| match block {
            ContentBlock::Text { text } => Some(RunEvent::Text(text.clone())),
            ContentBlock::Thinking { thinking } => Some(RunEvent::Thinking(thinking.clone())),
            ContentBlock::ToolUse { id, name, input } => Some(RunEvent::ToolUse {
                id: id.clone(),
                name: name.clone(),
                input: input.clone(),
            }),
            _ => None,
        }));
        for (id, content, is_error) in &progress.results {
            catch_up.push(RunEvent::ToolResult {
                id: id.clone(),
                content: content.clone(),
                is_error: *is_error,
            });
        }
        if let Some(id) = &progress.running {
            catch_up.push(RunEvent::ToolStart { id: id.clone() });
        }
        if let Some(number) = progress.folded {
            catch_up.push(RunEvent::Folded { number });
        }
        if let Some(size) = progress.context {
            catch_up.push(RunEvent::Usage(size));
        }
        if let Some(error) = &progress.auto_failed {
            catch_up.push(RunEvent::Compacted {
                error: Some(error.clone()),
            });
        }
        if let Some((id, reason)) = &progress.approval {
            catch_up.push(RunEvent::Approval {
                id: id.clone(),
                reason: reason.clone(),
            });
        }
        catch_up.extend(progress.subagents.values().cloned().map(RunEvent::Subagent));
        drop(progress);
        follow(catch_up, receiver)
    }

    /// Stops the session's run, if it has one, and those of its subagents; what they said so far
    /// is kept, and tool calls they were waiting for are given up and cancelled.
    pub fn stop(&self, session: i64) {
        if let Some(run) = self.active.lock().unwrap().get(&session) {
            run.stopped.send_replace(true);
        }
        self.stop_subagents(session);
    }

    /// Whether the session's run may start subagents: not after [`Runs::end_subagents`]. Asked with
    /// `subagent_starts` held.
    pub fn may_start_subagents(&self, session: i64) -> bool {
        let active = self.active.lock().unwrap();
        active.get(&session).is_none_or(|run| !run.subagents_over.load(Ordering::Relaxed))
    }

    /// Stops the session's subagents but not its own run, which can't start any more of them. False
    /// when one hasn't ended after [`SUBAGENTS_END_TIMEOUT`].
    pub async fn end_subagents(&self, session: i64) -> bool {
        {
            // One that's being started has started by then, and is stopped too.
            let _starting = self.subagent_starts.lock().await;
            if let Some(run) = self.active.lock().unwrap().get(&session) {
                run.subagents_over.store(true, Ordering::Relaxed);
            }
        }
        // Asked before stopping them, so an end isn't missed.
        let mut ended = self.ended();
        self.stop_subagents(session);
        tokio::time::timeout(SUBAGENTS_END_TIMEOUT, async {
            while self.running_subagents(Some(session)) > 0 && ended.changed().await.is_ok() {}
        })
        .await
        .is_ok()
    }

    /// Stops the runs of the session's subagents.
    fn stop_subagents(&self, session: i64) {
        let active = self.active.lock().unwrap();
        for run in active.values().filter(|run| run.parent == Some(session)) {
            run.stopped.send_replace(true);
        }
    }
}

/// How a run ended, kept on its session (see `sessions::record_end`) for the packages that started
/// it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// It asked the provider again with tool results as many times as its limit (see `max_rounds`)
    /// allows, the limit it carries.
    RoundLimit(usize),
    /// The provider failed, the answer broke off, or something couldn't be stored.
    Error(String),
    /// The model finished its turn.
    EndTurn,
    /// Stopped by hand or by a package.
    Stopped,
}

impl Outcome {
    /// As the status reply names it.
    pub fn name(&self) -> &'static str {
        match self {
            Self::RoundLimit(_) => "round_limit",
            Self::Error(_) => "error",
            Self::EndTurn => "end_turn",
            Self::Stopped => "stopped",
        }
    }

    /// The error's text, for `Error`.
    pub fn error(&self) -> Option<&str> {
        match self {
            Self::Error(error) => Some(error),
            _ => None,
        }
    }

    /// What a subagent that ended so is to its parent: `done`, `failed` or `stopped`.
    pub fn subagent_status(name: &str) -> &'static str {
        match name {
            "end_turn" => "done",
            "stopped" => "stopped",
            _ => "failed",
        }
    }
}

/// How a compaction in the middle of a run that answers went.
enum AutoCompaction {
    /// With the session's messages, ending with the summary.
    Compacted(Vec<Message>),
    /// There was nothing to compact: the run goes on as it was.
    NotDone,
    /// It failed, as shown: the run goes on as it was.
    Failed,
    /// The run was stopped meanwhile.
    Stopped,
}

/// How one answer of the provider ended.
enum Ending {
    Stopped(StopReason),
    Failed(String),
    /// The run was stopped.
    Cancelled,
}

impl Run {
    fn send(&self, event: RunEvent) {
        // What a subagent's parent hears about.
        let tell = self.parent.is_some()
            && matches!(
                event,
                RunEvent::ToolUse { .. } | RunEvent::Approval { .. } | RunEvent::Answered { .. }
            );
        let mut progress = self.progress.lock().unwrap();
        let reply = &mut progress.reply;
        match &event {
            RunEvent::Text(text) => add_text(reply, text),
            RunEvent::Thinking(thinking) => add_thinking(reply, thinking),
            RunEvent::ToolUse { id, name, input } => {
                reply.push(ContentBlock::ToolUse {
                    id: id.clone(),
                    name: name.clone(),
                    input: input.clone(),
                });
                progress.tool_calls += 1;
                progress.activity = Some(activity(name, input));
            }
            RunEvent::Approval { id, reason } => {
                progress.approval = Some((id.clone(), reason.clone()));
            }
            RunEvent::Answered { .. } => progress.approval = None,
            RunEvent::ToolStart { id } => progress.running = Some(id.clone()),
            RunEvent::ToolResult {
                id,
                content,
                is_error,
            } => {
                progress.running = None;
                progress.results.push((id.clone(), content.clone(), *is_error));
            }
            RunEvent::Message(message) => {
                // Stored results are in the messages now.
                if message.role == "user" {
                    progress.running = None;
                    progress.results.clear();
                }
                progress.stored.push(Arc::clone(message));
            }
            RunEvent::Usage(size) => progress.context = Some(*size),
            RunEvent::Folded { number } => progress.folded = Some(*number),
            RunEvent::Compacting => progress.compacting = true,
            RunEvent::Compacted { error } => {
                progress.compacting = false;
                progress.auto_failed = error.clone();
            }
            RunEvent::Subagent(state) => {
                progress.subagents.insert(state.id, state.clone());
            }
            RunEvent::Error(_) | RunEvent::Next | RunEvent::Done => {}
        }
        // Nobody watching is fine.
        let _ = self.events.send(event);
        drop(progress);
        if tell {
            self.tell_parent(None);
        }
    }

    /// For a subagent: tells its parent's run, if it goes on, how this one is: running (or
    /// waiting for an approval), or ended so.
    fn tell_parent(&self, end: Option<&Outcome>) {
        let Some(parent) = self.parent else {
            return;
        };
        let state = {
            let progress = self.progress.lock().unwrap();
            let status = match end {
                Some(end) => Outcome::subagent_status(end.name()),
                None if progress.approval.is_some() => "waiting_for_approval",
                None => "running",
            };
            Subagent {
                id: self.session,
                status,
                tool_calls: progress.tool_calls,
                activity: progress.activity.clone(),
            }
        };
        let Some(runs) = self.runs.upgrade() else {
            return;
        };
        let run = runs.active.lock().unwrap().get(&parent).cloned();
        if let Some(run) = run {
            run.send(RunEvent::Subagent(state));
        }
    }

    /// The text of the replies the run stored.
    fn said(&self) -> String {
        self.replies().join("\n\n")
    }

    /// The text of each reply the run stored, of those that have some.
    fn replies(&self) -> Vec<String> {
        let progress = self.progress.lock().unwrap();
        let replies = progress.stored.iter().filter(|message| message.role == "assistant");
        replies
            .map(|message| {
                let blocks = message.content.as_array().into_iter().flatten();
                let texts: Vec<_> = blocks
                    .filter(|block| block["type"] == "text")
                    .filter_map(|block| block["text"].as_str())
                    .collect();
                texts.join("\n\n")
            })
            .filter(|text| !text.is_empty())
            .collect()
    }

    /// Tells the voice conversation beside the session how the run ended.
    async fn tell_voice(&self, context: &Context, user: i64, end: &Outcome) {
        let asks = uis::is_waiting(&context.db, self.session).await.unwrap_or_else(|err| {
            tracing::error!(?err, session = self.session, "couldn't read whether a session waits");
            false
        });
        self.tell_news(context, user, News::of(end, asks)).await;
    }

    async fn tell_news(&self, context: &Context, user: i64, news: News) {
        let said = self.replies().pop().unwrap_or_default();
        context.runs.voices.tell(&context.db, self.session, user, news, &said).await;
    }

    async fn stopped(&self) {
        let mut stopped = self.stopped.subscribe();
        let _ = stopped.wait_for(|stopped| *stopped).await;
    }

    async fn answer(&self, context: &Context, request: Request) -> Outcome {
        let end = match request.kind.clone() {
            Kind::Reply => self.answer_rounds(context, request).await,
            Kind::Compact { instructions } => {
                let trigger = Trigger::Command {
                    instructions: instructions.as_deref(),
                };
                match self
                    .compact(context, &request, &request.messages, Vec::new(), trigger)
                    .await
                {
                    Some(error) => Outcome::Error(error),
                    None => self.ended(None),
                }
            }
        };
        match &end {
            Outcome::RoundLimit(limit) => self.send(RunEvent::Error(format!(
                "stopped after {limit} rounds of tool calls; send a message to go on"
            ))),
            Outcome::Error(error) => self.send(RunEvent::Error(error.clone())),
            Outcome::EndTurn | Outcome::Stopped => {}
        }
        end
    }

    /// How the run ends after the provider's answer ended so: stopped when it was, else as the
    /// answer did.
    fn ended(&self, ending: Option<Ending>) -> Outcome {
        match ending {
            Some(Ending::Failed(error)) => Outcome::Error(error),
            _ if *self.stopped.borrow() => Outcome::Stopped,
            Some(Ending::Cancelled) => Outcome::Stopped,
            Some(Ending::Stopped(_)) | None => Outcome::EndTurn,
        }
    }

    async fn answer_rounds(&self, context: &Context, mut request: Request) -> Outcome {
        let session = request.session;
        let setup = match &request.setup {
            Some(setup) => Arc::clone(setup),
            None => {
                let (provider, model) = (&request.provider, &request.model);
                Arc::new(Setup::new(context, request.who, request.user, provider, model).await)
            }
        };
        let _ = self.setup.set(Arc::clone(&setup));
        self.settle(context, &mut request, &setup).await;
        if *self.stopped.borrow() {
            return Outcome::Stopped;
        }
        // The window of the model that answers, for its replies' context size.
        let window = setup.window;
        let toolset = &setup.toolset;
        let mut images = Loader::new(context.tools.api(), setup.vision);
        let mut messages = match provider_messages(&request.messages, &mut images).await {
            Ok(messages) => messages,
            Err(err) => return Outcome::Error(format!("a stored message couldn't be read: {err}")),
        };
        // How many tokens the model saw last time, as the last measured reply left it: what decides
        // when to compact.
        let mut used = sessions::context_size(&context.db, session)
            .await
            .ok()
            .and_then(|size| size.used)
            .and_then(|used| u64::try_from(used).ok());
        // How many of the run's compactions by itself failed.
        let mut failures = 0;
        let limit = max_rounds(request.parent);
        // On an auto model, which tier answers each request.
        let routing = Routing::of(
            context.providers.routes(),
            &request.provider,
            &request.model,
            session,
            request.parent,
            request.side_job,
        )
        .await;
        // A side job goes on from its parent's conversation, until its model has answered in it.
        let mut branch_of = request
            .parent
            .filter(|_| side_job::is_new_branch(&request.messages))
            .map(conversation_name);

        for round in 0.. {
            if round == limit {
                return Outcome::RoundLimit(limit);
            }
            let due = compact::due(used, window).filter(|_| failures < MAX_AUTO_FAILURES);
            if let Some(percent) = due {
                match self.compact_by_itself(context, &request, percent, window).await {
                    AutoCompaction::Compacted(stored) => {
                        messages = match provider_messages(&stored, &mut images).await {
                            Ok(messages) => messages,
                            Err(err) => {
                                return Outcome::Error(format!(
                                    "a stored message couldn't be read: {err}"
                                ));
                            }
                        };
                        used = None;
                        branch_of = None;
                    }
                    AutoCompaction::NotDone => {}
                    AutoCompaction::Failed => failures += 1,
                    AutoCompaction::Stopped => return Outcome::Stopped,
                }
            }
            let body = MessagesRequest {
                model: request.model.clone(),
                effort: request.effort,
                system: Some(setup.system.clone()),
                messages: messages.clone(),
                tools: toolset.definitions(),
                // Lets the provider continue its own session for this one.
                session: Some(conversation_name(session)),
                branch_of: branch_of.clone(),
            };
            let tier = match &routing {
                Some(routing) => Some(routing.tier(&context.db, round == 0).await),
                None => None,
            };
            let (ending, usage, served) = self
                .relay(&context.providers, &request.provider, &body, tier)
                .await;

            // What was said is kept, also when it was stopped or broke off.
            let reply = std::mem::take(&mut self.progress.lock().unwrap().reply);
            if reply.is_empty() {
                return self.ended(Some(ending));
            }
            let reply = ProviderMessage {
                role: Role::Assistant,
                content: reply,
            };
            let measured = match usage {
                Some(usage) => {
                    used = Some(usage.context());
                    ContextChange::Measured { usage, window }
                }
                None => ContextChange::Keep,
            };
            let stored = self
                .store(&context.db, session, &reply, measured, served.as_ref())
                .await;
            if let Err(err) = stored {
                return Outcome::Error(err);
            }
            branch_of = None;
            let calls: Vec<_> = reply
                .tool_uses()
                .map(|(id, name, input)| (id.to_owned(), name.to_owned(), input.clone()))
                .collect();
            if calls.is_empty() {
                return self.ended(Some(ending));
            }

            // Every call gets a result, also when they don't run, so the conversation goes on
            // from here.
            let (results, message) = match &ending {
                Ending::Stopped(StopReason::ToolUse) => {
                    let caller = tools::Caller {
                        session,
                        user: request.user,
                        unattended: request.unattended,
                        provider: &request.provider,
                        model: &request.model,
                        effort: request.effort,
                        call: "",
                        context,
                    };
                    self.run_tools(context, toolset, &calls, &caller).await
                }
                _ => (HashMap::new(), None),
            };
            if let Some(routing) = &routing {
                routing.after_calls(&context.db, &calls, &results).await;
            }
            let not_run = match &ending {
                Ending::Stopped(StopReason::ToolUse) | Ending::Cancelled => {
                    "the user stopped the run before this call finished"
                }
                _ => "the reply broke off, so this call didn't run",
            };
            let not_run = [Block::text(not_run)];
            let content: Vec<_> = calls
                .iter()
                .map(|(id, _, _)| match results.get(id) {
                    Some((content, is_error)) => tool_result(id, content, *is_error),
                    None => tool_result(id, &not_run, true),
                })
                .collect();
            // Stored with the images' references; the provider gets the images (or notes).
            let content = Value::Array(content);
            let stored = self
                .store_content(&context.db, session, "user", &content, ContextChange::Keep, None)
                .await;
            if let Err(err) = stored {
                return Outcome::Error(err);
            }
            let mut content = content;
            images.resolve(&mut content).await;
            let mut results_message = match serde_json::from_value(content) {
                Ok(content) => ProviderMessage {
                    role: Role::User,
                    content,
                },
                Err(err) => {
                    return Outcome::Error(format!("the tool results couldn't be read: {err}"));
                }
            };
            // Stored on its own, as the user's; the provider gets it with the results.
            if let Some(text) = message {
                let message = ProviderMessage {
                    role: Role::User,
                    content: vec![ContentBlock::Text { text }],
                };
                let stored = self
                    .store(&context.db, session, &message, ContextChange::Keep, None)
                    .await;
                if let Err(err) = stored {
                    return Outcome::Error(err);
                }
                results_message.content.extend(message.content);
            }
            match ending {
                Ending::Stopped(StopReason::ToolUse) if !*self.stopped.borrow() => {}
                ending => return self.ended(Some(ending)),
            }
            messages.push(reply);
            messages.push(results_message);
        }
        unreachable!("the rounds end at the limit")
    }

    /// Compacts the session in the middle of a run that answers, as its context is `percent` full.
    /// A failure is shown and the run goes on as it was; it tries again before the next request.
    async fn compact_by_itself(
        &self,
        context: &Context,
        request: &Request,
        percent: u64,
        window: Option<u64>,
    ) -> AutoCompaction {
        let load = || async {
            let mut conn = context.db.acquire().await?;
            sessions::load_conversation(&mut conn, request.session).await
        };
        let messages = match load().await {
            Ok(messages) => messages,
            Err(err) => {
                tracing::error!(?err, "couldn't read the messages to compact");
                return AutoCompaction::NotDone;
            }
        };
        // Some messages are kept word for word after the summary; those the run answers aren't
        // summarised.
        // From a side job's parent nothing is kept: its last request isn't what this run works on.
        let own = side_job::own_start(&messages);
        let (summarised, kept) = compact::keep(&messages[own..], window);
        let summarised = &messages[..own + summarised];
        // Nothing said since the last summary: another one wouldn't make it smaller.
        if !has_news(summarised) {
            return AutoCompaction::NotDone;
        }
        self.send(RunEvent::Compacting);
        let trigger = Trigger::Auto { percent };
        let failed = self.compact(context, request, summarised, kept, trigger).await;
        if *self.stopped.borrow() {
            return AutoCompaction::Stopped;
        }
        if let Some(error) = failed {
            tracing::warn!(session = request.session, %error, "an automatic compaction failed");
            self.send(RunEvent::Compacted { error: Some(error) });
            return AutoCompaction::Failed;
        }
        let messages = match load().await {
            Ok(messages) => messages,
            Err(err) => {
                tracing::error!(?err, "couldn't read the messages after compacting");
                let error = "the summary is stored, but the messages couldn't be read again";
                self.send(RunEvent::Compacted {
                    error: Some(error.into()),
                });
                return AutoCompaction::Failed;
            }
        };
        self.send(RunEvent::Compacted { error: None });
        AutoCompaction::Compacted(messages)
    }

    /// Runs the calls one after another, in the reply's order, as a later one may depend on an
    /// earlier one (an edit, then a command that runs it). Stops when the run is stopped. Returns
    /// the results of those that finished, by call id, and the message the user declined one with.
    async fn run_tools(
        &self,
        context: &Context,
        toolset: &Toolset,
        calls: &[(String, String, Value)],
        caller: &tools::Caller<'_>,
    ) -> (HashMap<String, (Vec<Block>, bool)>, Option<String>) {
        let mut results = HashMap::new();
        let mut declined = false;
        let mut message = None;
        let error = |text: &str| (vec![Block::text(text)], true);
        for (id, name, input) in calls {
            if declined {
                self.finish(&mut results, id, error(SKIPPED));
                continue;
            }
            if self.side_job && toolset.only_for_sessions(name) {
                self.finish(&mut results, id, error(side_job::REFUSED));
                continue;
            }
            if let Some(reason) = toolset.approval(name, input) {
                let asked = async {
                    let news = News::Approval { call: activity(name, input), reason: reason.clone() };
                    self.tell_news(context, caller.user, news).await;
                    let answer = self.ask(id, reason).await;
                    self.tell_news(context, caller.user, News::Over).await;
                    answer
                };
                let answer = tokio::select! {
                    answer = asked => Some(answer),
                    () = self.stopped() => None,
                };
                self.answer.lock().unwrap().take();
                self.send(RunEvent::Answered { id: id.clone() });
                let refusal = match answer {
                    // Stopped.
                    None => break,
                    Some(Some(Decision::Approve)) => None,
                    Some(Some(Decision::Decline { message: None })) => Some(DECLINED),
                    Some(Some(Decision::Decline { message: text })) => {
                        message = text;
                        Some(DECLINED_WITH_MESSAGE)
                    }
                    Some(None) => Some(NOT_ANSWERED),
                };
                if let Some(refusal) = refusal {
                    self.finish(&mut results, id, error(refusal));
                    declined = true;
                    continue;
                }
            }
            self.send(RunEvent::ToolStart { id: id.clone() });
            let caller = tools::Caller {
                call: id,
                ..*caller
            };
            let result = async {
                let output = context.tools.call(toolset, name, input, &caller).await;
                let content = tools::result_content(context.tools.api(), &output).await;
                (content, output.is_error)
            };
            let result = tokio::select! {
                result = result => result,
                // Dropping the call closes its connection, which isn't enough for its package to
                // tell a stop from a restart: it's told.
                () = self.stopped() => {
                    context.tools.give_up(toolset, name, input, &caller);
                    break;
                }
            };
            self.finish(&mut results, id, result);
        }
        (results, message)
    }

    /// A call's result, for the page now and for the results message later.
    fn finish(
        &self,
        results: &mut HashMap<String, (Vec<Block>, bool)>,
        id: &str,
        (content, is_error): (Vec<Block>, bool),
    ) {
        self.send(RunEvent::ToolResult {
            id: id.to_owned(),
            content: content.clone(),
            is_error,
        });
        results.insert(id.to_owned(), (content, is_error));
    }

    /// Waits for the user to approve the call; `None` when they don't answer in time.
    async fn ask(&self, id: &str, reason: String) -> Option<Decision> {
        let (sender, receiver) = oneshot::channel();
        *self.answer.lock().unwrap() = Some((id.to_owned(), sender));
        self.send(RunEvent::Approval {
            id: id.to_owned(),
            reason,
        });
        tokio::time::timeout(APPROVAL_TIMEOUT, receiver)
            .await
            .ok()
            .and_then(Result::ok)
    }

    /// Stores a message; a reply with what answered it.
    async fn store(
        &self,
        db: &SqlitePool,
        session: i64,
        message: &ProviderMessage,
        context: ContextChange,
        served_by: Option<&ServedBy>,
    ) -> Result<(), String> {
        let role = match message.role {
            Role::User => "user",
            Role::Assistant => "assistant",
        };
        let content = serde_json::to_value(&message.content).expect("blocks serialize");
        self.store_content(db, session, role, &content, context, served_by)
            .await
    }

    /// Stores a message as it's given, e.g. with marks on its blocks that the provider API doesn't
    /// have.
    async fn store_content(
        &self,
        db: &SqlitePool,
        session: i64,
        role: &str,
        content: &Value,
        context: ContextChange,
        served_by: Option<&ServedBy>,
    ) -> Result<(), String> {
        match sessions::store_message(db, session, role, content, context, served_by).await {
            Ok(message) => {
                self.send(RunEvent::Message(Arc::new(message)));
                if let Some(size) = context.size() {
                    self.send(RunEvent::Usage(size));
                }
                Ok(())
            }
            Err(err) => {
                tracing::error!(?err, "couldn't store a message");
                Err("the reply couldn't be stored".into())
            }
        }
    }

    /// Passes the provider's answer on until it ends or the run is stopped; an auto model's comes
    /// from the route of `tier`. Returns how it ended, with the tokens it took if the provider said
    /// (the last report, should it send more), and what answered, unless nothing did.
    async fn relay(
        &self,
        providers: &Providers,
        provider: &str,
        request: &MessagesRequest,
        tier: Option<Tier>,
    ) -> (Ending, Option<Usage>, Option<ServedBy>) {
        let (served, answer) = match providers.answer(provider, request, tier).await {
            Ok(answer) => answer,
            Err(error) => return (Ending::Failed(error), None, None),
        };
        let served = Some(served);
        let mut answer = std::pin::pin!(answer);
        let mut usage = None;
        loop {
            let event = tokio::select! {
                event = answer.next() => event,
                // Dropping the answer closes the connection, which stops the provider.
                () = self.stopped() => return (Ending::Cancelled, usage, served),
            };
            let Some(event) = event else {
                return (Ending::Failed("the answer ended early".into()), usage, served);
            };
            match event {
                Event::Text { text } => self.send(RunEvent::Text(text)),
                Event::Thinking { thinking } => self.send(RunEvent::Thinking(thinking)),
                Event::ToolUse { id, name, input } => {
                    self.send(RunEvent::ToolUse { id, name, input });
                }
                Event::Usage(reported) => usage = Some(reported),
                Event::Error { message, .. } => return (Ending::Failed(message), usage, served),
                Event::Stop { reason } => return (Ending::Stopped(reason), usage, served),
                Event::Unknown => {}
            }
        }
    }
}

/// What the provider knows a session's conversation as.
fn conversation_name(session: i64) -> String {
    format!("agent-session-{session}")
}

/// Adds more text to a reply on its way.
pub fn add_text(reply: &mut Vec<ContentBlock>, text: &str) {
    match reply.last_mut() {
        Some(ContentBlock::Text { text: last }) => last.push_str(text),
        _ => reply.push(ContentBlock::Text { text: text.to_owned() }),
    }
}

/// Adds more reasoning to a reply on its way.
pub fn add_thinking(reply: &mut Vec<ContentBlock>, thinking: &str) {
    match reply.last_mut() {
        Some(ContentBlock::Thinking { thinking: last }) => last.push_str(thinking),
        _ => reply.push(ContentBlock::Thinking { thinking: thinking.to_owned() }),
    }
}

/// The results of a reply's calls (the call, its content, and whether it failed) as the message that
/// the provider gets, with their images.
pub async fn results_message(
    images: &mut Loader<'_>,
    results: &[(String, Vec<Block>, bool)],
) -> Result<ProviderMessage, String> {
    let mut content: Value = results
        .iter()
        .map(|(id, content, is_error)| tool_result(id, content, *is_error))
        .collect();
    images.resolve(&mut content).await;
    let content = serde_json::from_value(content)
        .map_err(|err| format!("the tool results couldn't be read: {err}"))?;
    Ok(ProviderMessage { role: Role::User, content })
}

/// A tool call in one line: its name and its input, cut short.
fn activity(name: &str, input: &Value) -> String {
    let line = format!("{name} {input}");
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= MAX_ACTIVITY_CHARS {
        return line;
    }
    let kept: String = line.chars().take(MAX_ACTIVITY_CHARS).collect();
    format!("{kept}…")
}

/// A tool result block as it's stored: like the provider API's, with the images' references.
fn tool_result(id: &str, content: &[Block], is_error: bool) -> Value {
    let mut block = json!({ "type": "tool_result", "tool_use_id": id, "content": content });
    if is_error {
        block["is_error"] = json!(true);
    }
    block
}

/// The stored messages as the provider takes them, from the last compaction's summary on, with the
/// images loaded (see `images.rs`). Messages of the same role in a row are joined, e.g. a new
/// message after the results of a stopped run's tool calls, or after a summary.
async fn provider_messages(
    stored: &[Message],
    images: &mut Loader<'_>,
) -> Result<Vec<ProviderMessage>, serde_json::Error> {
    let mut messages: Vec<ProviderMessage> = Vec::new();
    let since = compact::since_compaction(stored);
    let attached = since
        .iter()
        .flat_map(|message| message.content.as_array().into_iter().flatten())
        .filter(|block| attachments::is_image(block))
        .count();
    images.count_attached(attached);
    for message in since {
        let mut content = message.content.clone();
        introduce_notes(&mut content);
        images.resolve(&mut content).await;
        let message: ProviderMessage =
            serde_json::from_value(json!({ "role": message.role, "content": content }))?;
        match messages.last_mut() {
            Some(last) if last.role == message.role => last.content.extend(message.content),
            _ => messages.push(message),
        }
    }
    Ok(messages)
}

/// Says in a note's text (see `sessions::add_note`) what it is, so the model doesn't take it for
/// something the user said to it.
fn introduce_notes(content: &mut Value) {
    let blocks = content.as_array_mut().into_iter().flatten();
    for block in blocks.filter(|block| block[sessions::NOTE].is_string()) {
        let from = match block[sessions::NOTE].as_str().unwrap_or_default() {
            "" => String::new(),
            package => format!(" from the package `{package}`"),
        };
        let text = block["text"].as_str().unwrap_or_default();
        block["text"] = json!(format!(
            "[A note{from}, added to the conversation for the user without asking you for a \
             reply:]\n\n{text}"
        ));
    }
}

/// `first`, then the run's events until it's done.
fn follow(
    first: Vec<RunEvent>,
    receiver: broadcast::Receiver<RunEvent>,
) -> impl Stream<Item = Result<SseEvent, Infallible>> + use<> {
    let done = first.iter().any(|event| matches!(event, RunEvent::Done));
    let live = stream::unfold((receiver, done), |(mut receiver, done)| async move {
        if done {
            return None;
        }
        loop {
            match receiver.recv().await {
                Ok(event) => {
                    let done = matches!(event, RunEvent::Done);
                    return Some((event, (receiver, done)));
                }
                // Too far behind to follow: the page reloads the stored messages when it's done.
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => {
                    return Some((RunEvent::Done, (receiver, true)));
                }
            }
        }
    });
    stream::iter(first).chain(live).map(|event| Ok(event.sse()))
}

/// An event of a run's stream, as a page gets it.
pub type SseItem = Result<SseEvent, Infallible>;

/// The events as a response.
pub fn sse(
    events: impl Stream<Item = SseItem> + Send + 'static,
) -> impl IntoResponse {
    Sse::new(events).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        images::{self, tests::fake_system},
        system_api::SystemApi,
    };

    /// The provider's messages, with no image to load.
    async fn plain(stored: &[Message]) -> Vec<ProviderMessage> {
        let api = SystemApi::at("http://127.0.0.1:9", "t");
        provider_messages(stored, &mut Loader::new(&api, true))
            .await
            .unwrap()
    }

    #[test]
    fn the_prompt_says_mermaid_blocks_are_drawn() {
        for approvals in [Approvals::Normal, Approvals::Relaxed] {
            let prompt = approvals.system_prompt("", None, 1, None);
            assert!(prompt.contains(
                "Answer in Markdown. ```mermaid code blocks are drawn as diagrams in the chat."
            ));
        }
    }

    #[test]
    fn the_prompt_names_the_session_and_its_user() {
        let prompt = Approvals::Normal.system_prompt("SKILLS", Some(3), 7, Some("alice"));
        let whose = "You're working for the user `alice` (their username on the system), in \
                     session 7 of the agent.";
        assert!(prompt.contains(&format!("\n\n{whose}\n\nSKILLS")), "{prompt}");
        assert!(prompt.contains("You are a subagent of session 3"));
        let prompt = Approvals::Relaxed.system_prompt("SKILLS", None, 7, None);
        assert!(prompt.contains("\n\nYou're in session 7 of the agent.\n\nSKILLS"));
        assert!(!prompt.contains("working for"));
    }

    #[test]
    fn subagents_get_more_rounds() {
        assert_eq!(max_rounds(None), 200);
        assert_eq!(max_rounds(Some(7)), 300);
    }

    #[tokio::test]
    async fn joins_messages_of_the_same_role() {
        let stored: Vec<Message> = serde_json::from_value(json!([
            {"id": 1, "role": "user", "content": [{"type": "text", "text": "a"}], "created_at": ""},
            {"id": 2, "role": "assistant", "content": [{"type": "tool_use", "id": "t", "name": "x", "input": {}}], "created_at": ""},
            {"id": 3, "role": "user", "content": [{"type": "tool_result", "tool_use_id": "t", "content": []}], "created_at": ""},
            {"id": 4, "role": "user", "content": [{"type": "text", "text": "b"}], "created_at": ""},
        ]))
        .unwrap();
        let messages = plain(&stored).await;
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[2].content.len(), 2);
        assert_eq!(messages[2].text(), "b");
    }

    #[tokio::test]
    async fn starts_at_the_last_summary() {
        let stored: Vec<Message> = serde_json::from_value(json!([
            {"id": 1, "role": "user", "content": [{"type": "text", "text": "a"}], "created_at": ""},
            {"id": 2, "role": "assistant", "content": [{"type": "text", "text": "b"}], "created_at": ""},
            {"id": 3, "role": "user", "content": [{"type": "text", "text": "summary", "compaction": true}], "created_at": ""},
            {"id": 4, "role": "user", "content": [{"type": "text", "text": "c"}], "created_at": ""},
        ]))
        .unwrap();
        let messages = plain(&stored).await;
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].text(), "summary\n\nc");
    }

    #[tokio::test]
    async fn loads_the_images_of_tool_results() {
        let (api, store) = fake_system().await;
        let data = images::tests::png_data(30, 20, false);
        let image = images::store(&api, "image/png", &data).await.unwrap();
        let content = [Block::text("a screenshot"), Block::Image(image.clone())];
        let stored: Vec<Message> = serde_json::from_value(json!([
            {"id": 1, "role": "user", "content": [{"type": "text", "text": "look"}], "created_at": ""},
            {"id": 2, "role": "assistant", "content": [{"type": "tool_use", "id": "t", "name": "x", "input": {}}], "created_at": ""},
            {"id": 3, "role": "user", "content": [tool_result("t", &content, false)], "created_at": ""},
        ]))
        .unwrap();
        // No base64 in what's stored.
        assert!(!stored[2].content.to_string().contains(&data[..40]));

        let messages = provider_messages(&stored, &mut Loader::new(&api, true)).await.unwrap();
        let (id, content, is_error) = messages[2].tool_results().next().unwrap();
        assert_eq!((id, is_error), ("t", false));
        assert_eq!(content[0], ContentBlock::Text { text: "a screenshot".into() });
        let ContentBlock::Image { media_type, data: sent } = &content[1] else {
            panic!("{content:?}")
        };
        assert_eq!(media_type, "image/png");
        let uploaded = store.lock().unwrap()[0].1.clone();
        let uploaded = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, uploaded);
        assert_eq!(sent, &uploaded);

        let messages = provider_messages(&stored, &mut Loader::new(&api, false)).await.unwrap();
        let (_, content, _) = messages[2].tool_results().next().unwrap();
        assert_eq!(
            content[1],
            ContentBlock::Text {
                text: "[image: image/png, 30x20; this model can't see images]".into()
            }
        );
    }

    /// Attached files become lines, and images also images, for a model with vision.
    #[tokio::test]
    async fn gives_the_model_attached_files() {
        use crate::automations::tests::{DOCX, PNG, fake_system};
        let api = SystemApi::at(&fake_system().await, "t");
        let file = |id: &str, name: &str, content_type: &str, size: u64| {
            json!({"type": "file", "file_id": id, "filename": name, "content_type": content_type, "size": size})
        };
        let stored: Vec<Message> = serde_json::from_value(json!([
            {"id": 1, "role": "user", "content": [
                {"type": "text", "text": "look"},
                file(DOCX, "report.docx", "application/msword", 2048),
                file(PNG, "shot.png", "image/png", 100),
                file("ffff", "gone.png", "image/png", 100),
                file(PNG, "huge.png", "image/png", images::MAX_BYTES as u64 + 1),
            ], "created_at": ""},
        ]))
        .unwrap();

        let messages = provider_messages(&stored, &mut Loader::new(&api, true)).await.unwrap();
        let content = &messages[0].content;
        assert_eq!(content.len(), 8, "{content:?}");
        let text = |block: &ContentBlock| match block {
            ContentBlock::Text { text } => text.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(text(&content[0]), "look");
        assert_eq!(
            text(&content[1]),
            format!("[Attached file: report.docx (application/msword, 2.0 KB), file id {DOCX}]")
        );
        assert!(text(&content[2]).starts_with("[Attached file: shot.png (image/png, 100 B)"));
        // Prepared like a tool's image.
        let ContentBlock::Image { media_type, data } = &content[3] else {
            panic!("{content:?}")
        };
        let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, data).unwrap();
        let image = image::load_from_memory(&bytes).unwrap();
        assert_eq!((image.width(), image.height(), media_type.as_str()), (40, 30, "image/png"));
        assert_eq!(text(&content[5]), "[image of file ffff: its file is gone from the file store]");
        assert_eq!(text(&content[7]), format!("[image of file {PNG}: not shown, as it's over 10 MB]"));

        // Lines only for a model that can't see images.
        let messages = provider_messages(&stored, &mut Loader::new(&api, false)).await.unwrap();
        assert_eq!(messages[0].content.len(), 5);
        assert!(messages[0].content.iter().all(|block| matches!(block, ContentBlock::Text { .. })));

        // Only the newest attached images.
        let many: Vec<Value> = (0..=images::MAX_ATTACHED_IMAGES)
            .map(|_| file(PNG, "s.png", "image/png", 100))
            .collect();
        let stored: Vec<Message> = serde_json::from_value(json!([
            {"id": 1, "role": "user", "content": many, "created_at": ""},
        ]))
        .unwrap();
        let messages = provider_messages(&stored, &mut Loader::new(&api, true)).await.unwrap();
        let content = &messages[0].content;
        assert!(text(&content[1]).contains("only the newest 20 attached images"), "{content:?}");
        let images = content.iter().filter(|block| matches!(block, ContentBlock::Image { .. }));
        assert_eq!(images.count(), images::MAX_ATTACHED_IMAGES);
    }

    #[test]
    fn stores_tool_results_as_before() {
        let block = tool_result("t", &[Block::text("ok")], false);
        let old = ContentBlock::ToolResult {
            tool_use_id: "t".into(),
            content: vec![ContentBlock::Text { text: "ok".into() }],
            is_error: false,
        };
        assert_eq!(block, serde_json::to_value(&old).unwrap());
        let failed = tool_result("t", &[], true);
        assert_eq!(failed["is_error"], true);
    }
}
