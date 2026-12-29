//! Work that's passed on by talking with the session itself (see `branch.rs`): the answer may have a
//! message for the session after [`MARK`], which is sent as the user's once they had a moment to stop
//! it. The conversation goes on meanwhile. When they talk on before it's sent, it's held until the next
//! answer, whose message takes its place: an empty one withdraws it. Without one it's sent as it was.

use std::{sync::Arc, time::Duration};

use serde_json::json;

use super::{Action, By, Entry, Running, Sender, Voice, name_session, split_at_mark};
use crate::{
    AppState,
    error::ApiError,
    queue,
    runs::At,
};

/// The name of the action that sends the message.
pub(super) const SEND_MESSAGE: &str = "send_message";
/// The line after which an answer has a message for the session.
const MARK: &str = "===";
/// How often it's looked whether anybody still sees a message that's held.
const LOOK_EVERY: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 15_000 });

/// An answer's text as the user gets it, and the message after it. While the answer is written, a last
/// line that may still become the mark is in neither.
pub(super) fn split_message(answer: &str) -> (&str, Option<&str>) {
    let (text, message) = split_at_mark(answer, MARK);
    (text, message.map(str::trim))
}

impl Voice {
    /// Does what the answer of the call `call` has for the session, which read the phrases up to
    /// `through`. A message that was held goes on its way, unless this one takes its place.
    pub(super) async fn pass_on(
        self: &Arc<Self>,
        state: &AppState,
        running: &mut Running,
        (call, through): (i64, i64),
        message: Option<&str>,
        sender: Sender,
    ) -> Result<(), ApiError> {
        let Some(text) = message else {
            return self.go_on(state, running).await;
        };
        self.stop_action(&state.db, running, By::Answer).await?;
        if text.is_empty() {
            return Ok(());
        }
        let data = json!({ "name": SEND_MESSAGE, "through": through, "text": text });
        let started = Entry::of_call("action_started", call, data);
        let Some(id) = self.record(&state.db, running, started).await? else {
            return Ok(());
        };
        let message = Some(text.to_owned());
        running.action = Some(Action { id, through, sender, message, countdown: None, held: None });
        self.start_countdown(state, running).await
    }

    /// The user talks on: a message waits for what the next answer makes of it, and the draft isn't
    /// sent.
    pub(super) async fn talked_on(
        self: &Arc<Self>,
        state: &AppState,
        running: &mut Running,
    ) -> Result<(), ApiError> {
        let Some(action) = running.action.as_mut().filter(|action| action.message.is_some()) else {
            return self.stop_action(&state.db, running, By::Speech).await;
        };
        if action.held.is_some() {
            return Ok(());
        }
        action.stop_timers();
        action.countdown = None;
        let id = action.id;
        let (voice, state_kept) = (Arc::clone(self), state.clone());
        let look = tokio::spawn(async move {
            loop {
                tokio::time::sleep(LOOK_EVERY).await;
                match voice.drop_unseen(&state_kept, id).await {
                    Ok(true) => {}
                    Ok(false) => return,
                    Err(err) => {
                        tracing::error!(?err, session = voice.session, "couldn't stop a voice message");
                    }
                }
            }
        });
        action.held = Some(look.abort_handle());
        self.record(&state.db, running, Entry::new("action_held", json!({ "action": id })))
            .await?;
        Ok(())
    }

    /// Stops the message that's held if no page shows it any more; whether it's still held.
    async fn drop_unseen(&self, state: &AppState, id: i64) -> Result<bool, ApiError> {
        let mut running = self.running.lock().await;
        let held = |action: &&mut Action| action.id == id && action.held.is_some();
        let Some(action) = running.action.as_mut().filter(held) else {
            return Ok(false);
        };
        if self.live.receiver_count() > 0 {
            return Ok(true);
        }
        // It's this task: ending the action mustn't abort it halfway.
        action.held = None;
        self.stop_action(&state.db, &mut running, By::Left).await?;
        Ok(false)
    }

    /// Counts a message that was held down again: nothing that was said since changes it.
    pub(super) async fn go_on(
        self: &Arc<Self>,
        state: &AppState,
        running: &mut Running,
    ) -> Result<(), ApiError> {
        let Some(look) = running.action.as_mut().and_then(|action| action.held.take()) else {
            return Ok(());
        };
        look.abort();
        self.start_countdown(state, running).await
    }

    /// Sends the message that waits, if any: at once, or into the queue while a run goes on.
    pub(super) async fn send_message(
        &self,
        state: &AppState,
        running: &mut Running,
    ) -> Result<(), ApiError> {
        let Some(action) = running.action.take_if(|action| action.message.is_some()) else {
            return Ok(());
        };
        action.stop_timers();
        let Action { id, through, sender: Sender { user, model }, message, .. } = action;
        let text = message.unwrap_or_default();
        let last = At::last_message(&state.db, self.session).await?;
        let sent = queue::enqueue(state, user, self.session, "message", &text, &[], model).await;
        let added = match sent {
            Ok(added) => added,
            Err(err) => {
                let data = json!({ "action": id, "error": self.reason(err) });
                self.record(&state.db, running, Entry::new("action_failed", data)).await?;
                return Ok(());
            }
        };
        let queued = !added.is_sent();
        let data = json!({ "action": id, "text": text, "through": through, "queued": queued });
        self.record(&state.db, running, Entry::new("message_sent", data)).await?;
        name_session(&state.db, self.session, &text).await?;
        // The run it started is the branch's own doing: the conversation goes on from there.
        if !queued
            && let Some(branch) = &mut running.branch
            && let Some(run) = state.runs.number(self.session)
        {
            branch.follow(last, run);
        }
        Ok(())
    }

    /// Why something couldn't be sent, for the user.
    pub(super) fn reason(&self, err: ApiError) -> String {
        match err {
            ApiError::BadRequest(message) | ApiError::Conflict(message) => message,
            err => {
                tracing::error!(?err, session = self.session, "couldn't send by voice");
                "something went wrong".to_owned()
            }
        }
    }
}

impl Running {
    /// The message that's held, for the next answer to change.
    pub(super) fn held(&self) -> Option<&str> {
        let action = self.action.as_ref().filter(|action| action.held.is_some())?;
        action.message.as_deref()
    }
}
