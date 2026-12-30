//! Folding finished work (see `folds.rs`), in sessions that work in branches. What was said and done
//! since a starting point is the session's open work (`open_from`, its first message). Once the user
//! moves on to something else, large open work is folded, and theirs is the first message of the new
//! open work.
//!
//! - When a run ends and the open work is large ([`threshold`]), the model writes its note, in the
//!   background: [`Runs::prepare_fold`]. The next run ends that, and goes on without folding when the
//!   note isn't ready.
//! - When the user's next message comes, its run first asks the model whether it goes on with the open
//!   work ([`Run::settle`]). It waits [`DECISION_TIMEOUT`] at most, and only a clear no folds.
//!   Either way the note is used up: the work goes on, and the next one is about all of it.
//!
//! Small open work isn't folded, so nothing is asked about it either, and ordinary chats cost no calls.
//! When it has grown large over several requests, the model says first which of them the present work
//! began with: what's before that was about something else, and joins what came before as it is.
//!
//! All these calls go on from the conversation beside it, as the model has it, so the provider's cache
//! has all but their end. They're kept in `fold_calls`. When one fails, nothing is folded.

use std::{sync::Arc, time::{Duration, Instant}};

use brxsys_provider_api::{
    ContentBlock, Effort, Event, Message as ProviderMessage, MessagesRequest, Role, Usage,
};
use futures_util::StreamExt;
use serde_json::{Value, json};
use sqlx::{FromRow, SqlitePool};

use super::{At, Context, Request, Run, RunEvent, Runs, Setup, Trunk, compact};
use crate::{
    AppState,
    error::ApiError,
    folds::{self, Fold},
    providers::ServedBy,
    sessions::{self, Message, Session},
    uis,
    user::User,
};

/// Open work is large from this many tokens, or this share of the model's window when that's less.
const MAX_THRESHOLD: u64 = 15_000;
const WINDOW_SHARE: u64 = 10;
/// How long the user's message waits for whether it goes on with the work.
const DECISION_TIMEOUT: Duration = Duration::from_secs(5);
/// How long the calls in the background may take.
const BACKGROUND_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// What a note is cut to, should the model write a much longer one, and what the calls quote of the
/// new message and of earlier ones, in characters.
const MAX_NOTE: usize = 6_000;
const MAX_NEW_MESSAGE: usize = 4_000;
const MAX_REQUEST: usize = 300;
/// How much of an answer is kept with its call.
const MAX_KEPT_ANSWER: usize = 200;

/// Asks for the note, with the start of the work's first request for `{request}`.
const NOTE_PROMPT: &str = "[This isn't from the user. Your work since their message \"{request}\" gets \
folded once they move on to something else: your reasoning, the tool calls and their results go away. \
Their messages and your answers stay, word for word, and so does all that was before. Write the note that \
stays with them. It has what you need to go on: what you found, with exact names, places and values, and \
what the values are in, such as the currency; what you changed; what you ruled out; what's still unknown; \
and where to look again for the rest. Leave out what doesn't matter to this conversation, and what your \
answers say already. Never claim more than you saw. No secrets such as passwords, tokens or keys: only \
where they are. At most 300 words, whatever was said about how to answer. Call no \
tools, and answer with only the note.]";

/// Asks whether a new message goes on with the work, and so needs its details, with the start of the
/// work's first request for `{request}`, and the message for `{message}`.
const DECIDE_PROMPT: &str = "[This isn't from the user, but a question on the side: nothing of it stays in \
the conversation. The user's next message is this:

<message>
{message}
</message>

Does it go on with your work since their message \"{request}\"? If it doesn't, the details of that work are \
put away before you answer: your reasoning, the tool calls and their results.
- GOES_ON: it's about that work, or about what that work was about. It asks to do, fix, change, check, \
decide or explain something of it, or answers what you asked. Also when it only might be, and also when you \
could answer it without the details.
- MOVED_ON: it's clearly about something else, which that work has no part in.
Call no tools, and answer with only that one word.]";
const MOVED_ON: &str = "MOVED_ON";

/// Asks which request the present work began with, with their numbered list for `{requests}`.
const START_PROMPT: &str = "[This isn't from the user, but a question on the side: nothing of it stays in \
the conversation. These are the user's latest messages:

{requests}

Which one did the work that the last of them belongs to begin with? One that goes on with what was before \
it, e.g. asks to fix, change, check or explain something of it, doesn't begin anything. When you can't \
tell, take the earlier one. Call no tools, and answer with only its number.]";

/// How large open work must be to be folded, in tokens, for a model with this window.
fn threshold(window: Option<u64>) -> usize {
    let tokens = window.map_or(MAX_THRESHOLD, |window| MAX_THRESHOLD.min(window / WINDOW_SHARE));
    usize::try_from(tokens).unwrap_or(usize::MAX)
}

/// A note that's ready, of the open work from its first to its last message.
#[derive(FromRow)]
struct Note {
    first_message: i64,
    last_message: i64,
    note: String,
    provider: String,
    model: String,
}

/// Forgets the session's open work: what's said next starts it anew.
pub async fn forget(conn: &mut sqlx::SqliteConnection, session: i64) -> Result<(), ApiError> {
    sqlx::query("UPDATE sessions SET open_from = NULL WHERE id = ?")
        .bind(session)
        .execute(&mut *conn)
        .await?;
    sqlx::query("DELETE FROM fold_notes WHERE session_id = ?")
        .bind(session)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// The conversation from the open work's first message on, as (before it, the work).
fn split(messages: &[Message], first: i64) -> (&[Message], &[Message]) {
    messages.split_at(messages.partition_point(|message| message.id < first))
}

/// The places in the work of the messages that asked for something: those that started a run, but for
/// the answers of UIs, which go on with the work that showed them.
fn requests(work: &[Message]) -> Vec<usize> {
    let declined = |at: usize| {
        let before = at.checked_sub(1).map(|before| &work[before].content);
        before.is_some_and(|content| content.to_string().contains(super::DECLINED_WITH_MESSAGE))
    };
    let marked = |message: &Message| {
        let mut blocks = message.content.as_array().into_iter().flatten();
        blocks.any(|block| [sessions::NOTE, sessions::UI_ANSWER].iter().any(|mark| block.get(mark).is_some()))
    };
    (0..work.len())
        .filter(|&at| {
            let message = &work[at];
            message.role == "user" && compact::is_written(message) && !marked(message) && !declined(at)
        })
        .collect()
}

/// A message's words, cut to `max` characters.
fn quote(message: &Message, max: usize) -> String {
    compact::clip(&folds::words(message), max)
}

/// The same in one line.
fn quote_line(message: &Message) -> String {
    let words = folds::words(message);
    compact::clip(&words.split_whitespace().collect::<Vec<_>>().join(" "), MAX_REQUEST)
}

/// A question to the session's model, beside its conversation.
struct Question<'a> {
    context: &'a Context,
    session: &'a Session,
    setup: Arc<Setup>,
    /// The conversation that it goes on from.
    stored: &'a [Message],
}

impl Question<'_> {
    /// The answer, unless it fails or takes longer than `limit`. The call is kept, whatever comes of it.
    async fn ask(
        &self,
        purpose: &str,
        prompt: String,
        effort: Option<Effort>,
        limit: Duration,
    ) -> Option<String> {
        let started = Instant::now();
        let mut usage = None;
        let mut served = None;
        let asked = self.answer(prompt, effort, &mut usage, &mut served);
        let answer = match tokio::time::timeout(limit, asked).await {
            Ok(answer) => answer,
            Err(_) => Err("it took too long".to_owned()),
        };
        let (kept, answer) = match answer {
            Ok(answer) => (compact::clip(answer.trim(), MAX_KEPT_ANSWER), Some(answer)),
            Err(error) => {
                tracing::warn!(session = self.session.id, purpose, %error, "couldn't ask about folding");
                (error, None)
            }
        };
        let kept = sqlx::query(
            "INSERT INTO fold_calls (session_id, purpose, answer, usage, served_by, ms)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(self.session.id)
        .bind(purpose)
        .bind(kept)
        .bind(usage.map(|usage: Usage| json!(usage).to_string()))
        .bind(served.map(|served: ServedBy| json!(served).to_string()))
        .bind(i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX))
        .execute(&self.context.db)
        .await;
        if let Err(err) = kept {
            tracing::error!(?err, "couldn't keep a call about folding");
        }
        answer
    }

    async fn answer(
        &self,
        prompt: String,
        effort: Option<Effort>,
        usage: &mut Option<Usage>,
        served: &mut Option<ServedBy>,
    ) -> Result<String, String> {
        let at = At::Idle {
            message: self.stored.last().map(|last| last.id),
            provider: self.setup.provider.clone(),
            model: self.setup.model.clone(),
            approvals: self.session.approvals.clone(),
        };
        let setup = Arc::clone(&self.setup);
        let trunk = Trunk::idle(self.context, self.session, at, setup, self.stored).await?;
        let added = ProviderMessage {
            role: Role::User,
            content: vec![ContentBlock::Text { text: prompt }],
        };
        let request = MessagesRequest {
            // A one-off: nothing goes on from it.
            session: None,
            ..trunk.request(String::new(), &[added], effort)
        };
        let providers = &self.context.providers;
        let (by, answer) = providers.answer(&self.setup.provider, &request, trunk.tier).await?;
        *served = Some(by);
        let mut answer = std::pin::pin!(answer);
        let mut text = String::new();
        while let Some(event) = answer.next().await {
            match event {
                Event::Text { text: more } => text.push_str(&more),
                Event::Usage(reported) => *usage = Some(reported),
                Event::Error { message, .. } => return Err(message),
                Event::Stop { .. } => break,
                _ => {}
            }
        }
        Ok(text)
    }
}

impl Run {
    /// Before the run answers the user's new message, the request's last: folds the open work before it
    /// when there's a note of it and the message is about something else, and then the request's messages
    /// are the conversation after that. Ends early when the run is stopped.
    pub(super) async fn settle(&self, context: &Context, request: &mut Request, setup: &Arc<Setup>) {
        if !setup.branches || request.parent.is_some() {
            return;
        }
        let folded = tokio::select! {
            folded = self.fold(context, request, setup) => folded,
            () = self.stopped() => return,
        };
        match folded {
            Ok(None) => {}
            Ok(Some(messages)) => request.messages = messages,
            Err(err) => {
                tracing::error!(?err, session = request.session, "couldn't fold a session's work");
            }
        }
    }

    /// The conversation after folding, if anything was folded.
    async fn fold(
        &self,
        context: &Context,
        request: &Request,
        setup: &Arc<Setup>,
    ) -> Result<Option<Vec<Message>>, ApiError> {
        let id = request.session;
        // Used up, whatever comes of it.
        let note: Option<Note> = sqlx::query_as(
            "DELETE FROM fold_notes WHERE session_id = ?
             RETURNING first_message, last_message, note, provider, model",
        )
        .bind(id)
        .fetch_optional(&context.db)
        .await?;
        let (Some(note), Some((new, earlier))) = (note, request.messages.split_last()) else {
            return Ok(None);
        };
        let session = sessions::get_owned(&context.app(), User(request.user), id).await?;
        let (_, work) = split(earlier, note.first_message);
        let is_old = work
            .iter()
            .any(|message| message.id > note.last_message && message.role == "assistant");
        let answers_ui = |block: &Value| block.get(sessions::UI_ANSWER).is_some();
        if session.open_from != Some(note.first_message)
            || is_old
            || new.content.as_array().into_iter().flatten().any(answers_ui)
        {
            return Ok(None);
        }
        let Some(first) = work.first() else { return Ok(None) };
        let prompt = DECIDE_PROMPT
            .replace("{request}", &quote_line(first))
            .replace("{message}", &quote(new, MAX_NEW_MESSAGE));
        let asked = async {
            // The model that has read the work, whichever answers now.
            let setup = if (&setup.provider, &setup.model) == (&note.provider, &note.model) {
                Arc::clone(setup)
            } else {
                let (provider, model) = (&note.provider, &note.model);
                Arc::new(Setup::new(context, request.who, request.user, provider, model).await)
            };
            let effort = lowest(setup.efforts.as_deref());
            let question = Question { context, session: &session, setup, stored: earlier };
            question.ask("decide", prompt, effort, DECISION_TIMEOUT).await
        };
        // The setup's packages may be slow too.
        let answer = tokio::time::timeout(DECISION_TIMEOUT, asked).await.ok().flatten();
        if !answer.is_some_and(|answer| moved_on(&answer)) {
            return Ok(None);
        }
        let Some((fold, size)) = keep_fold(&context.db, id, note, work, new.id).await? else {
            return Ok(None);
        };
        self.send(RunEvent::Folded { number: fold.number });
        self.send(RunEvent::Usage(size));
        let mut conn = context.db.acquire().await?;
        Ok(Some(sessions::load_conversation(&mut conn, id).await?))
    }
}

/// Only a clear answer folds: the word alone, whatever its case and marks.
fn moved_on(answer: &str) -> bool {
    let word = answer.trim_matches(|c: char| !c.is_alphanumeric());
    word.eq_ignore_ascii_case(MOVED_ON)
}

/// The lowest effort that the model takes.
fn lowest(offered: Option<&[Effort]>) -> Option<Effort> {
    match offered {
        Some(offered) => Effort::ALL.into_iter().find(|effort| offered.contains(effort)),
        None => Some(Effort::Low),
    }
}

/// Folds the work, and starts the next one with the message `new`; not when the session no longer works
/// in branches. With how full its context is now.
async fn keep_fold(
    db: &SqlitePool,
    session: i64,
    note: Note,
    work: &[Message],
    new: i64,
) -> Result<Option<(Fold, sessions::ContextSize)>, ApiError> {
    let last = work.last().map_or(note.last_message, |last| last.id);
    let mut tx = db.begin().await?;
    let moved = sqlx::query(
        "UPDATE sessions SET open_from = ? WHERE id = ? AND open_from = ? AND work_in_branches",
    )
    .bind(new)
    .bind(session)
    .bind(note.first_message)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if moved == 0 {
        return Ok(None);
    }
    let number: i64 =
        sqlx::query_scalar("SELECT COALESCE(MAX(number), 0) + 1 FROM folds WHERE session_id = ?")
            .bind(session)
            .fetch_one(&mut *tx)
            .await?;
    let tokens = |messages: &[Message]| i64::try_from(folds::tokens(messages)).unwrap_or(i64::MAX);
    let mut fold = Fold {
        number,
        first_message: note.first_message,
        last_message: last,
        note: note.note,
        uis: uis::lines(&mut *tx, session, &calls(work)).await?.join("\n"),
        tokens_before: tokens(work),
        tokens_after: 0,
    };
    fold.tokens_after = tokens(&fold.view(work));
    sqlx::query(
        "INSERT INTO folds (session_id, number, first_message, last_message, folded_before, note, uis,
                            tokens_before, tokens_after)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(session)
    .bind(fold.number)
    .bind(fold.first_message)
    .bind(fold.last_message)
    .bind(new)
    .bind(&fold.note)
    .bind(&fold.uis)
    .bind(fold.tokens_before)
    .bind(fold.tokens_after)
    .execute(&mut *tx)
    .await?;
    let more = fold.tokens_after - fold.tokens_before;
    let size = sessions::grow_context(&mut *tx, session, more).await?;
    tx.commit().await?;
    Ok(Some((fold, size)))
}

/// The ids of the tool calls in the messages.
fn calls(messages: &[Message]) -> Vec<&str> {
    let blocks = messages.iter().filter_map(|message| message.content.as_array()).flatten();
    blocks.filter(|block| block["type"] == "tool_use").filter_map(|block| block["id"].as_str()).collect()
}

impl Runs {
    /// After a run that asked with `setup`: writes the note of the session's open work, if that's large,
    /// in the background, until the session's next run.
    pub(super) fn prepare_fold(
        self: &Arc<Self>,
        context: Context,
        session: i64,
        user: i64,
        setup: Arc<Setup>,
        effort: Option<Effort>,
    ) {
        // Held until it's in the list, so a run that starts now ends it.
        let active = self.active.lock().unwrap();
        if active.contains_key(&session) {
            return;
        }
        let task = tokio::spawn(async move {
            if let Err(err) = prepare(&context, session, User(user), setup, effort).await {
                // The session may have been deleted meanwhile.
                tracing::warn!(?err, session, "couldn't prepare folding a session's work");
            }
        });
        let mut folding = self.folding.lock().unwrap();
        folding.retain(|_, task| !task.is_finished());
        folding.insert(session, task.abort_handle());
        drop(active);
    }

    /// Ends the writing of the session's note, if it goes on.
    pub fn stop_folding(&self, session: i64) {
        if let Some(task) = self.folding.lock().unwrap().remove(&session) {
            task.abort();
        }
    }
}

async fn prepare(
    context: &Context,
    id: i64,
    user: User,
    setup: Arc<Setup>,
    effort: Option<Effort>,
) -> Result<(), ApiError> {
    let session = sessions::get_owned(&context.app(), user, id).await?;
    let Some(mut first) = session.open_from.filter(|_| session.work_in_branches) else {
        return Ok(());
    };
    let mut conn = context.db.acquire().await?;
    let stored = sessions::load_conversation(&mut conn, id).await?;
    drop(conn);
    let threshold = threshold(setup.window);
    let is_large = |work: &[Message]| folds::work_tokens(work) > threshold;
    let (_, mut work) = split(&stored, first);
    // An unanswered UI keeps the work open, and so does a subagent that still runs: a later answer may
    // want its report.
    if !is_large(work)
        || context.runs.running_subagents(Some(id)) > 0
        || uis::is_open(&context.db, id, &calls(work)).await?
    {
        return Ok(());
    }
    let question = Question { context, session: &session, setup, stored: &stored };

    // It became large with the last request, over several.
    let requests = requests(work);
    if let [.., last] = requests[..]
        && requests.len() > 1
        && !is_large(&work[..last])
    {
        let lines: Vec<_> = requests
            .iter()
            .enumerate()
            .map(|(at, &request)| format!("{}. {}", at + 1, quote_line(&work[request])))
            .collect();
        let prompt = START_PROMPT.replace("{requests}", &lines.join("\n"));
        let effort = lowest(question.setup.efforts.as_deref());
        let answer = question.ask("start", prompt, effort, BACKGROUND_TIMEOUT).await;
        let began = answer.and_then(|answer| number(&answer)).and_then(|number| number.checked_sub(1));
        // The first one is where it starts already.
        if let Some(&at) = began.filter(|&at| at > 0).and_then(|at| requests.get(at)) {
            let start = work[at].id;
            let moved = sqlx::query("UPDATE sessions SET open_from = ? WHERE id = ? AND open_from = ?")
                .bind(start)
                .bind(id)
                .bind(first)
                .execute(&context.db)
                .await?
                .rows_affected();
            if moved == 0 {
                return Ok(());
            }
            first = start;
            work = &work[at..];
            if !is_large(work) {
                return Ok(());
            }
        }
    }

    let (Some(request), Some(last)) = (work.first(), work.last()) else {
        return Ok(());
    };
    let prompt = NOTE_PROMPT.replace("{request}", &quote_line(request));
    let Some(note) = question.ask("note", prompt, effort, BACKGROUND_TIMEOUT).await else {
        return Ok(());
    };
    if note.trim().is_empty() {
        return Ok(());
    }
    sqlx::query(
        "INSERT OR REPLACE INTO fold_notes (session_id, first_message, last_message, note, provider, model)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(id)
    .bind(first)
    .bind(last.id)
    .bind(compact::clip(note.trim(), MAX_NOTE))
    .bind(&question.setup.provider)
    .bind(&question.setup.model)
    .execute(&context.db)
    .await?;
    Ok(())
}

/// The first number in an answer.
fn number(answer: &str) -> Option<usize> {
    let from = answer.find(|c: char| c.is_ascii_digit())?;
    let digits = answer[from..].split(|c: char| !c.is_ascii_digit()).next()?;
    digits.parse().ok()
}

impl Context {
    fn app(&self) -> AppState {
        AppState::from(self.clone())
    }
}

#[cfg(test)]
mod tests;
