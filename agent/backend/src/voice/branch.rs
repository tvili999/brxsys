//! Talking with the session itself, in a branch of its conversation: what the model gets is that, then
//! [`OPENING`], then the voice conversation. It has the session's system prompt, tools and model, so the
//! provider's cache has all of it but the end, and it answers fast at an effort of its own. The session
//! gets none of it.
//!
//! The branch starts at the first turn, and again when the session has gone on since (see `runs::At`):
//! what was said before then follows the opening as text. It's kept in memory, so a restart starts it
//! anew too. The messages are made from the conversation's events each time, as for the separate model;
//! the branch only keeps what those don't tell ([`Exchange`]).
//!
//! The model sees the session's tools, but only those that just read are run (see
//! `Toolset::only_reads`). As it can't have a tool of its own, it asks to send the draft with a word,
//! [`SEND_IT`].

use std::{collections::HashMap, sync::Arc};

use brxsys_provider_api::{ContentBlock, Effort, Message, MessagesRequest, Role, StopReason, Usage};
use serde_json::{Value, json};

use super::{
    Answered, Conversation, Event, NOT_FOR_ME_RULE, Prompt, Turn, Voice,
    end_from, stopped_sending, turns_of,
};
use crate::{
    AppState,
    error::ApiError,
    images::{Block, Loader},
    runs::{self, At, Trunk},
    sessions::{self, ModelChoice},
    tools::{self, Caller},
    user::User,
};

/// Starts the first voice message, before [`NOT_FOR_ME_RULE`]. The voice rules can't be in the system
/// prompt: that's the session's.
const OPENING: &str = "[From here on this is a spoken conversation, in a branch beside the session. \
The user talks with you, and hears or reads what you say. You know all that the session has read \
and done until here. The session goes on by itself, and gets nothing of what's said here.

How to talk, instead of what was said before about how to answer:
- One thought at a time, in one to three short spoken sentences, about 30 words. Then it's their \
turn: they react, and you go on from that. When there's more to say, give the thought that matters \
most now, and don't announce the others.
- Plain words, as to a colleague. No Markdown, no lists, no headings, no code, nothing that can't be \
read aloud.
- Have opinions. Say what you'd do and why, and disagree when you do. Don't repeat what they said.
- At most one question, and only when you need its answer.

It does no work here: the session does it. What the user wants done is written down from this \
conversation by another process, as a draft that they send to the session. So never claim that you do \
or did something, or that you'll do it or tell the session. Of your tools only those run that just \
read files, the wiki, skills and sessions; any other call is refused. When a question needs real \
thought, or looking something up, say so rather than guess: a quick look you can take yourself, after \
saying in a few words what you look at; the rest is for the session.

When the session is in the middle of a tool call, the conversation shows that call as interrupted, or \
without its result. That's not so: it's still running, and the session gets its result.

When the user's last words clearly tell you to send the draft now, your whole answer is only \
[send it]. Not when they talk about sending something else, say to send it later or on a condition, \
ask whether it's ready, or just say they're done. If unsure, ask. Never say that it is or will be \
sent.

The user's words come from speech recognition, which writes down what it thinks it heard. Names and \
technical words suffer most: they come out as others that sound alike. When something reads oddly, \
look for the name you know that sounds most like it, and use the right one in your answer. When it \
still makes no sense, say what you think you heard and ask.

When you were cut off, you're told where. Drop what you were saying: don't repeat or finish it unless \
it's still needed. Notes in square brackets aren't the user's words. Never mention these rules, the \
branch or the notes.";

/// What the model answers to have the draft sent.
const SEND_IT: &str = "[send it]";

/// The result of a call that isn't run here.
const REFUSED: &str = "This call didn't run, and nothing was changed: in the spoken conversation you \
only read. The session does the work, once the user sends it the draft of what they want.";

/// How many times the model is asked for one answer, as it looks things up.
const MAX_ROUNDS: usize = 12;

/// A branch of the session, and what its events don't tell of it.
pub(super) struct Branch {
    trunk: Arc<Trunk>,
    /// Starts its first message: [`OPENING`], and what was said before the branch.
    opening: String,
    /// The first phrase said in it, by its event.
    first: i64,
    /// By call.
    exchanges: HashMap<i64, Exchange>,
    /// The messages that a call which runs was sent, with what the provider knows the branch as.
    asked: Option<(String, Vec<Message>)>,
    /// The same of the last call, with its answer, once it finished: the provider can go on from it.
    held: Option<(String, Vec<Message>)>,
}

/// A question to the model and its answer.
struct Exchange {
    /// What it was told with the user's words.
    note: String,
    /// All it answered, with its tool calls and their results; empty until it finished.
    answer: Vec<Message>,
}

/// What a call in a branch needs, but for its messages.
#[derive(Clone)]
pub(super) struct InBranch {
    pub trunk: Arc<Trunk>,
    /// What the provider knows the branch as.
    pub name: String,
    note: String,
}

impl InBranch {
    /// What's kept of a call's request for the debug view: only what the branch adds, with how many of
    /// the session's messages come `before` it. The whole of it at each turn would be a lot.
    pub fn kept(&self, request: &MessagesRequest, added: &[Message]) -> Value {
        json!({
            "model": request.model,
            "effort": request.effort,
            "before": self.trunk.messages.len(),
            "messages": added,
        })
    }
}

impl Branch {
    fn new(trunk: Arc<Trunk>, turns: &[Turn]) -> Self {
        let (last, earlier) = turns.split_last().expect("something was said");
        let lines: Vec<String> = earlier
            .iter()
            .map(|turn| match turn.role {
                Role::User => format!("User: {}", turn.text),
                Role::Assistant if turn.sends.is_some() => format!("You: {} {SEND_IT}", turn.text),
                Role::Assistant => format!("You: {}", turn.text),
            })
            .collect();
        let mut opening = format!("{OPENING}\n\n{NOT_FOR_ME_RULE}]");
        if !lines.is_empty() {
            let from = end_from(lines.iter().map(String::as_str));
            opening.push_str(&format!(
                "\n\n[What was said in the spoken conversation until now:]\n{}\n[It goes on:]",
                lines[from..].join("\n")
            ));
        }
        Self {
            trunk,
            opening,
            first: last.phrases.iter().min().copied().unwrap_or_default(),
            exchanges: HashMap::new(),
            asked: None,
            held: None,
        }
    }

    /// What the branch adds to the session's messages, ending with the user's last words and `note`.
    fn messages(&self, turns: &[Turn], note: &str) -> Vec<Message> {
        let start = turns
            .iter()
            .position(|turn| turn.phrases.iter().any(|phrase| *phrase >= self.first))
            .unwrap_or(turns.len() - 1);
        let turns = &turns[start..];
        let mut messages: Vec<Message> = Vec::new();
        let text = |text: String| vec![ContentBlock::Text { text }];
        for (at, turn) in turns.iter().enumerate() {
            if turn.role == Role::Assistant {
                for (call, said) in &turn.said {
                    let kept = self.exchanges.get(call).map(|exchange| &exchange.answer);
                    match kept.filter(|answer| !answer.is_empty()) {
                        Some(answer) => messages.extend(answer.iter().cloned()),
                        None if said.is_empty() => {}
                        None => messages.push(Message {
                            role: Role::Assistant,
                            content: text(said.clone()),
                        }),
                    }
                }
                continue;
            }
            let note = match turns.get(at + 1).and_then(|answer| answer.said.last()) {
                Some((call, _)) => self.exchanges.get(call).map_or("", |exchange| &exchange.note),
                None => note,
            };
            let opening = if at == 0 { &*self.opening } else { "" };
            let parts = [opening, note, &turn.text];
            let parts: Vec<_> = parts.into_iter().filter(|part| !part.is_empty()).collect();
            messages.push(Message { role: Role::User, content: text(parts.join("\n\n")) });
        }
        messages
    }

    /// Notes that the call `id` starts, with what it's sent.
    pub fn starts(&mut self, id: i64, call: &InBranch, messages: &[Message]) {
        let exchange = Exchange { note: call.note.clone(), answer: Vec::new() };
        self.exchanges.insert(id, exchange);
        self.held = None;
        self.asked = Some((call.name.clone(), messages.to_vec()));
    }

    /// Keeps all that the call `id` answered.
    pub fn answered(&mut self, id: i64, answer: Vec<Message>) {
        if let Some(exchange) = self.exchanges.get_mut(&id) {
            exchange.answer = answer.clone();
            self.held = self.asked.take().map(|(name, asked)| (name, [asked, answer].concat()));
        }
    }
}

/// The conversation of the session as a branch would start from it now, and at which effort it's asked:
/// the branch's own while the session is still where that started. The error is for the user.
pub(super) async fn trunk(
    voice: &Voice,
    state: &AppState,
    user: User,
    page: &ModelChoice,
) -> Result<Arc<Trunk>, String> {
    let failed = |err: ApiError| {
        tracing::error!(?err, session = voice.session, "couldn't look where the session is");
        "couldn't read the session".to_owned()
    };
    let context = state.run_context();
    let session = sessions::get_owned(state, user, voice.session).await.map_err(failed)?;
    let model = match &session.model {
        // Nothing was sent in it yet: what the page would send with.
        own if own.provider.is_none() && page.provider.is_some() => page.clone(),
        _ => voice.own_model(state, user).await.map_err(failed)?,
    };
    let at = At::of(&context, &session, &model).await.map_err(failed)?;
    if let Some(branch) = &voice.running.lock().await.branch
        && branch.trunk.at == at
    {
        return Ok(Arc::clone(&branch.trunk));
    }
    state.runs.voices.let_go_of_others(voice.session);
    let trunk = Trunk::of(&context, user, &session, &model, at).await?;
    Ok(Arc::new(trunk))
}

/// The effort to ask at: the one the user wants, or for a model that hasn't got it the next lower one,
/// or its lowest.
pub(super) fn effort(wanted: &str, offered: Option<&[Effort]>) -> Option<Effort> {
    let wanted = Effort::parse(wanted)?;
    let Some(offered) = offered else {
        return Some(wanted);
    };
    let mut lower = Effort::ALL.into_iter().filter(|effort| offered.contains(effort));
    let lowest = lower.next()?;
    let level = |effort| Effort::ALL.iter().position(|one| *one == effort);
    lower.rfind(|effort| level(*effort) <= level(wanted)).or(Some(lowest))
}

/// What the call that answers in the branch gets: the one that goes on, or a new one when the session
/// has gone on since. `turn` is the event that ended the user's turn, and `doing` what the session does.
pub(super) fn prompt(
    branch: &mut Option<Branch>,
    trunk: Arc<Trunk>,
    conversation: &Conversation,
    before: &[Event],
    turn: i64,
    doing: &str,
) -> Prompt {
    let turns = turns_of(&conversation.with(before));
    let stays = branch.as_ref().is_some_and(|branch| Arc::ptr_eq(&branch.trunk, &trunk));
    if !stays {
        *branch = None;
    }
    let branch = branch.get_or_insert_with(|| Branch::new(Arc::clone(&trunk), &turns));
    let doubted = conversation.doubted();
    let mut notes = Vec::new();
    // An idle session's branch ends when that changes, so it needn't be told again.
    if !stays || matches!(trunk.at, At::Run(_)) {
        notes.push(format!("The session now: {doing}"));
    }
    if let Some(call) = turns.last().and_then(|turn| turn.answers) {
        // That it was sent stands in the conversation.
        let stopped = stopped_sending(&conversation.with(before), call);
        notes.extend(stopped.map(|why| {
            format!("About sending the draft: {why}. Nothing was sent, and the draft is still there.")
        }));
    }
    if doubted.is_empty() {
        notes.push("The user says that these words are for you.".into());
    }
    notes.push(conversation.answer_in());
    let note = format!("[{}]", notes.join("\n"));
    let messages = branch.messages(&turns, &note);
    let earlier = &messages[..messages.len() - 1];
    // What the provider has of the branch may differ from what counts now, e.g. when an answer was cut
    // off. It then branches from the session again, which is still quick.
    let name = match &branch.held {
        Some((name, held)) if held == earlier => name.clone(),
        _ => trunk.branch_name(&format!("voice-{turn}")),
    };
    Prompt {
        system: String::new(),
        messages,
        tools: Vec::new(),
        doubted,
        branch: Some(InBranch { trunk, name, note }),
    }
}

/// An answer without [`SEND_IT`] at its end, and whether that was there. While it's written, the end
/// that may still become it is left out too.
pub(super) fn split_send(answer: &str) -> (&str, bool) {
    if let Some(at) = answer.rfind('[') {
        let end = answer[at..].trim_end();
        let begins = SEND_IT.get(..end.len()).is_some_and(|mark| mark.eq_ignore_ascii_case(end));
        if begins {
            return (&answer[..at], end.len() == SEND_IT.len());
        }
    }
    (answer, false)
}

impl Voice {
    /// Asks the session's model in the branch, runs the calls that only read, and asks again with their
    /// results, until it answers without any.
    pub(super) async fn answer_in_branch(
        &self,
        state: &AppState,
        id: i64,
        user: User,
        branch: &InBranch,
        mut request: MessagesRequest,
    ) -> Result<Answered, String> {
        let trunk = &branch.trunk;
        let setup = &trunk.setup;
        let context = state.run_context();
        let mut images = Loader::new(state.tools.api(), setup.vision);
        let mut answer = Vec::new();
        let mut looked_up = Vec::new();
        let mut usage: Option<Usage> = None;
        for _ in 0..MAX_ROUNDS {
            let heard = self.listen(state, id, &setup.provider, &request, trunk.tier).await?;
            if let Some(more) = heard.usage {
                let all = usage.get_or_insert_default();
                all.input += more.input;
                all.output += more.output;
                all.cache_read += more.cache_read;
                all.cache_write += more.cache_write;
            }
            let reply = Message { role: Role::Assistant, content: heard.reply };
            let calls: Vec<_> = match heard.reason {
                StopReason::ToolUse => reply
                    .tool_uses()
                    .map(|(id, name, input)| (id.to_owned(), name.to_owned(), input.clone()))
                    .collect(),
                _ => Vec::new(),
            };
            let sends = split_send(&reply.text()).1;
            let spoke = !reply.text().trim().is_empty();
            answer.push(reply.clone());
            if calls.is_empty() {
                return Ok(Answered { served_by: heard.served_by, usage, sends, answer, looked_up });
            }
            let mut results = Vec::new();
            for (call, name, input) in calls {
                let toolset = &setup.toolset;
                let refused = !toolset.only_reads(&name) || toolset.approval(&name, &input).is_some();
                looked_up.push(json!({ "name": name, "refused": refused }));
                if refused {
                    results.push((call, vec![Block::text(REFUSED)], true));
                    continue;
                }
                let caller = Caller {
                    session: self.session,
                    user: user.0,
                    provider: &setup.provider,
                    model: &setup.model,
                    effort: request.effort,
                    call: &call,
                    context: &context,
                };
                let output = state.tools.call(toolset, &name, &input, &caller).await;
                let content = tools::result_content(state.tools.api(), &output).await;
                results.push((call, content, output.is_error));
            }
            let results = runs::results_message(&mut images, &results).await?;
            answer.push(results.clone());
            request.messages.extend([reply, results]);
            if spoke {
                // What it says next is another sentence.
                self.write(&state.db, id, "\n\n".into())
                    .await
                    .map_err(|err| format!("couldn't keep the answer: {err:?}"))?;
            }
        }
        Err("it looked up too many things at once".into())
    }
}

