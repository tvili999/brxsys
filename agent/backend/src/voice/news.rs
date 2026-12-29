//! What the session did meanwhile, for a user who talks with the session itself: when its run ends, or
//! waits for them, the conversation is told ([`Voices::tell`]), and the panel asks for an answer at the
//! next pause, as at the end of a turn. Nothing is told while no page shows the panel.

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use serde_json::json;
use sqlx::SqlitePool;
use tokio::sync::broadcast;

use super::{
    Entry, Event, Live, Purpose, Running, TalkWith, Voice, Voices, clip_end, clip_start, own_preferences,
};
use crate::{error::ApiError, runs::Outcome, user::User};

/// How much of the session's last message the news has, in characters: its end.
const MAX_SAID: usize = 4_000;
const MAX_REASON: usize = 1_000;
/// How long after its last page closed the panel may still be open: a page comes back when only its
/// connection broke off.
pub(super) const AWAY: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 15_000 });

/// Something the user wants to know of the session.
pub enum News {
    /// It finished its turn.
    Done,
    /// The same, and it waits for the user's answer of what it shows on the screen.
    Asks,
    Failed(String),
    /// It waits for the user to approve the call, for the `reason`.
    Approval { call: String, reason: String },
    /// It doesn't wait for that any more, or was stopped: there's nothing to tell, also not of the
    /// approval.
    Over,
}

impl News {
    /// How a run that answers ended.
    pub fn of(end: &Outcome, asks: bool) -> Self {
        match end {
            Outcome::EndTurn if asks => Self::Asks,
            Outcome::EndTurn => Self::Done,
            Outcome::Stopped => Self::Over,
            Outcome::Error(error) => Self::Failed(error.clone()),
            Outcome::RoundLimit(limit) => {
                Self::Failed(format!("it stopped after {limit} rounds of tool calls"))
            }
        }
    }

    fn name(&self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Asks => "asks",
            Self::Failed(_) => "failed",
            Self::Approval { .. } => "approval",
            Self::Over => "over",
        }
    }
}

/// A page that shows the panel, for as long as it's kept.
pub(super) struct Page {
    pub live: broadcast::Receiver<Live>,
    left: Arc<Mutex<Option<Instant>>>,
}

impl Drop for Page {
    fn drop(&mut self) {
        *self.left.lock().unwrap() = Some(Instant::now());
    }
}

impl Voice {
    fn is_open(&self) -> bool {
        let is_back_soon = |left: Instant| left.elapsed() < AWAY;
        self.live.receiver_count() > 0 || self.left.lock().unwrap().is_some_and(is_back_soon)
    }

    /// Opens a page. What the session did before the panel was open isn't told: it's on the screen.
    pub(super) async fn open(&self, db: &SqlitePool, running: &mut Running) -> Result<Page, ApiError> {
        if !self.is_open() {
            running.opened =
                sqlx::query_scalar("SELECT COALESCE(MAX(id), 0) FROM voice_events WHERE session_id = ?")
                    .bind(self.session)
                    .fetch_one(db)
                    .await?;
        }
        Ok(Page { live: self.live.subscribe(), left: Arc::clone(&self.left) })
    }
}

impl Voices {
    /// Tells the session's voice conversation the news, with what the session `said` last, if somebody
    /// talks with the session itself now. Not being able to is logged, not fatal.
    pub async fn tell(&self, db: &SqlitePool, session: i64, user: i64, news: News, said: &str) {
        if let Err(err) = self.try_tell(db, session, user, news, said).await {
            tracing::error!(?err, session, "couldn't tell a voice conversation the news");
        }
    }

    async fn try_tell(
        &self,
        db: &SqlitePool,
        session: i64,
        user: i64,
        news: News,
        said: &str,
    ) -> Result<(), ApiError> {
        let voice = self.active.lock().unwrap().get(&session).cloned();
        let is_over = matches!(news, News::Over);
        // That it's over counts later too, for an approval that was told of.
        let Some(voice) = voice.filter(|voice| is_over || voice.is_open()) else {
            return Ok(());
        };
        if !is_over && own_preferences(db, User(user)).await?.talk_with != TalkWith::Session {
            return Ok(());
        }
        let mut data = json!({ "state": news.name() });
        if !is_over {
            data["text"] = json!(clip_start(said.trim(), MAX_SAID));
        }
        match news {
            News::Failed(error) => data["error"] = json!(clip_end(&error, MAX_REASON)),
            News::Approval { call, reason } => {
                data["tool"] = json!(call);
                data["reason"] = json!(clip_end(&reason, MAX_REASON));
            }
            News::Done | News::Asks | News::Over => {}
        }
        let mut running = voice.running.lock().await;
        if !is_over {
            // The next answer is to know all that was done until now.
            running.branch = None;
        }
        voice.record(db, &mut running, Entry::new("session_news", data)).await?;
        Ok(())
    }
}

/// What the model is told of the news.
pub(super) fn note(event: &Event) -> String {
    let data = &event.data.0;
    let text = |key: &str| data[key].as_str().unwrap_or_default().to_owned();
    let what = match data["state"].as_str().unwrap_or_default() {
        "failed" => format!("its work failed: {}", text("error")),
        "asks" => "it's done for now, and waits for the user's answer to what it shows on the screen".into(),
        "approval" => format!(
            "it waits for the user to approve a tool call on the screen: {}. Why it asks: {}",
            text("tool"),
            text("reason")
        ),
        _ => "it finished its work".into(),
    };
    let said = match event.text() {
        "" => String::new(),
        said => format!("\nIts last message: {said}"),
    };
    format!("[News of the session: {what}.{said}]")
}

/// The events without the news that there's nothing to tell of any more: of an approval that was over
/// before an answer told of it.
pub(super) fn without_old(mut events: Vec<Event>) -> Vec<Event> {
    let mut old = HashSet::new();
    let mut approvals = Vec::new();
    let mut told = HashMap::new();
    for event in &events {
        match event.kind.as_str() {
            "session_news" if event.data.0["state"] == "approval" => approvals.push(event.id),
            "session_news" => {
                old.extend(approvals.drain(..));
                if event.data.0["state"] == "over" {
                    old.insert(event.id);
                }
            }
            "call_started" => {
                told.insert(event.id, event.data.0["news"].as_i64().unwrap_or_default());
            }
            "call_finished" if event.is_for(Purpose::Reply) => {
                let told = event.call_id.and_then(|call| told.get(&call)).copied().unwrap_or_default();
                approvals.retain(|approval| *approval > told);
            }
            _ => {}
        }
    }
    events.retain(|event| !old.contains(&event.id));
    events
}
