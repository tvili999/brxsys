//! Side jobs: subagents that know the whole conversation of the session that started them
//! (`agents_start` with `with_conversation`, for a session that works in branches). A side job is a
//! branch of its parent's conversation: what its model gets is that, as it was then, and then the job.
//! The parent only gets the answer, so its own context stays small.
//!
//! The provider's cache has all that the parent's model has read, as long as the model, the system
//! prompt and the tools are the same. So a side job asks as its parent would (see [`Who`]), and what
//! other subagents are told in the system prompt starts its first message. The tools that subagents
//! don't have are refused when it calls them ([`REFUSED`]).
//!
//! The parent's messages aren't copied: they never change, so the session only keeps up to which one
//! it knows them (`branch_at`, see `sessions::load_conversation`).

use std::sync::Arc;

use serde_json::{Value, json};

use super::{Approvals, Context, Setup, compact::is_compaction, tool_result, trunk};
use crate::sessions::{self, Message, Session};

/// The field that marks the text block that starts a side job's own part of the conversation, with
/// its parent's id. The page shows it as a line.
const MARKER: &str = "side_job";

/// Starts a side job's first message, with its session's id for `{session}`.
const OPENING: &str = "[From here on you're in a side job: a branch of this conversation, in a \
session of its own ({session}). You know everything above. The session you branched from goes on by \
itself, and sees nothing of what you do here but your last message.

Do only the job below. Calls above may look interrupted, or have no result yet, such as the \
`agents_start` call that started this side job. They go on: the session gets their results, and does \
the rest of its work itself, so leave everything else that's still open above to it.

You can't ask the user anything, and nobody answers questions in your replies: when something is \
unclear, make a sensible choice and say which. Where the rules say to ask the user, say so in your \
last message instead. The tools for subagents and for showing UIs are refused here.

Your last message is all that the session gets, and stays in its context: make it short, and complete \
on its own, with the exact names, places and numbers. The job:]";

/// The result of a call to a tool that subagents don't have.
pub(super) const REFUSED: &str = "This call didn't run: you're in a side job, which can't start or \
wait for subagents, nor show UIs. Do the job yourself, and answer in text.";

/// As whom a run asks its model: what its system prompt and its tools depend on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Who {
    pub session: i64,
    /// The session that started it, for a subagent.
    pub parent: Option<i64>,
    /// Whether it works in branches: it may start side jobs.
    pub branches: bool,
    /// Whether it has folded work, which it can read back.
    pub folds: bool,
    pub approvals: Approvals,
}

impl Who {
    /// The session itself, or for a side job its parent.
    pub fn of(session: &Session) -> Self {
        let approvals = Approvals::parse(&session.approvals).unwrap_or_default();
        match session.parent_id {
            Some(parent) if session.branch_at.is_some() => Self {
                session: parent,
                parent: None,
                // Else it couldn't have started it.
                branches: true,
                folds: session.has_folds,
                approvals,
            },
            parent => Self {
                session: session.id,
                parent,
                branches: session.work_in_branches,
                folds: session.has_folds,
                approvals,
            },
        }
    }
}

/// What a side job starts from: the conversation of a session whose run goes on.
pub struct SideJob {
    parent: i64,
    /// What the parent's run asks its model with.
    pub setup: Arc<Setup>,
    /// The parent's last message.
    pub at: i64,
    /// The results of that message's calls: those that have none yet get one that says so.
    results: Vec<Value>,
}

impl SideJob {
    /// Of the session as it is now. The error is for its model.
    pub async fn of(context: &Context, parent: i64) -> Result<Self, String> {
        let run = context.runs.active.lock().unwrap().get(&parent).cloned();
        // As its run began, whatever the switch says since: the model has the tools of then.
        let started = run.and_then(|run| Some((run.setup.get().cloned()?, run)));
        let Some((setup, run)) = started.filter(|(setup, _)| setup.branches) else {
            return Err("this session doesn't work in branches, so with_conversation can't be \
                        used: start the subagent without it, with all it needs in the prompt"
                .into());
        };
        let finished = run.progress.lock().unwrap().results.clone();
        let stored = sessions::recent_messages(&context.db, parent, 1).await.map_err(|err| {
            tracing::error!(?err, session = parent, "couldn't read the messages to branch from");
            "couldn't read the session's messages"
        })?;
        let last = stored.last().ok_or("nothing was said in the session yet")?;
        let results = trunk::open_results(last, &finished, trunk::UNFINISHED)
            .iter()
            .map(|(id, content, is_error)| tool_result(id, content, *is_error))
            .collect();
        Ok(Self { parent, setup, at: last.id, results })
    }

    /// The blocks before the job in the first message of `session`, which does it.
    pub fn opening(&self, session: i64) -> Vec<Value> {
        let text = OPENING.replace("{session}", &session.to_string());
        let opening = json!({ "type": "text", "text": text, MARKER: self.parent });
        self.results.iter().cloned().chain([opening]).collect()
    }
}

fn is_opening(message: &Message) -> bool {
    let blocks = message.content.as_array();
    blocks.is_some_and(|blocks| blocks.iter().any(|block| block.get(MARKER).is_some()))
}

/// Where a conversation's own messages start: after its parent's for a side job, else at the first.
pub(super) fn own_start(messages: &[Message]) -> usize {
    messages.iter().position(is_opening).unwrap_or(0)
}

/// Whether it's a side job's conversation that its model hasn't answered in yet: the provider then
/// goes on from the parent's.
pub(super) fn is_new_branch(messages: &[Message]) -> bool {
    messages
        .iter()
        .rev()
        .take_while(|message| message.role == "user" && !is_compaction(message))
        .any(is_opening)
}

#[cfg(test)]
mod tests;
