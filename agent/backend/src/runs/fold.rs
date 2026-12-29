//! Preparing to fold finished work (see `folds.rs`), in sessions that work in branches. What was said and
//! done since a starting point is the session's open work (`open_from`, its first message).
//!
//! When a run ends and the open work is large ([`threshold`]), the model writes its note, in the
//! background: [`Runs::prepare_fold`]. The next run ends that. The call goes on from the conversation
//! beside it, as the model has it, so the provider's cache has all but its end. It's kept in `fold_calls`.

use std::{sync::Arc, time::{Duration, Instant}};

use brxsys_provider_api::{
    ContentBlock, Effort, Event, Message as ProviderMessage, MessagesRequest, Role, Usage,
};
use futures_util::StreamExt;
use serde_json::json;

use super::{At, Context, Runs, Setup, Trunk, compact};
use crate::{
    AppState,
    error::ApiError,
    folds,
    providers::ServedBy,
    sessions::{self, Message, Session},
    user::User,
};

/// Open work is large from this many tokens, or this share of the model's window when that's less.
const MAX_THRESHOLD: u64 = 15_000;
const WINDOW_SHARE: u64 = 10;
/// How long the calls in the background may take.
const BACKGROUND_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// What a note is cut to, should the model write a much longer one, and what the calls quote of a
/// request, in characters.
const MAX_NOTE: usize = 6_000;
const MAX_REQUEST: usize = 300;
/// How much of an answer is kept with its call.
const MAX_KEPT_ANSWER: usize = 200;

/// Asks for the note, with the start of the work's first request for `{request}`.
const NOTE_PROMPT: &str = "[This isn't from the user. Your work since their message \"{request}\" gets \
folded once they move on to something else: your reasoning, the tool calls and their results go away. \
Their messages and your answers stay, word for word, and so does all that was before. Write the note that \
stays with them. It has what you need to go on: what you found, with exact names, places and values; what \
you changed; what you ruled out; what's still unknown; and where to look again for the rest. Leave out \
what doesn't matter to this conversation, and what your answers say already. Never claim more than you \
saw. No secrets such as passwords, tokens or keys: only where they are. At most 300 words, whatever was \
said about how to answer. Call no tools, and answer with only the note.]";

/// How large open work must be to be folded, in tokens, for a model with this window.
fn threshold(window: Option<u64>) -> usize {
    let tokens = window.map_or(MAX_THRESHOLD, |window| MAX_THRESHOLD.min(window / WINDOW_SHARE));
    usize::try_from(tokens).unwrap_or(usize::MAX)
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

/// The start of a message's words, in one line.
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
    let Some(first) = session.open_from.filter(|_| session.work_in_branches) else {
        return Ok(());
    };
    let mut conn = context.db.acquire().await?;
    let stored = sessions::load_conversation(&mut conn, id).await?;
    drop(conn);
    let (_, work) = split(&stored, first);
    if folds::work_tokens(work) <= threshold(setup.window) {
        return Ok(());
    }
    let question = Question { context, session: &session, setup, stored: &stored };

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

impl Context {
    fn app(&self) -> AppState {
        AppState::from(self.clone())
    }
}

#[cfg(test)]
mod tests;
