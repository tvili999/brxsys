//! A session's conversation as its model has it now, for another one to branch from it: what the
//! provider has read of it is reused, and the session never gets what the branch adds (see
//! `voice/branch.rs`).

use std::sync::Arc;

use brxsys_provider_api::{Effort, Message as ProviderMessage, MessagesRequest};
use sqlx::SqlitePool;

use super::{
    Block, Context, Loader, Setup, Who, conversation_name, provider_messages, results_message,
};
use crate::{
    error::ApiError,
    router::{Routing, Tier},
    sessions::{self, Message, ModelChoice, Session},
    user::User,
};

/// Stand for the results of calls that have none.
pub(super) const UNFINISHED: &str = "[This call isn't finished: the session is still busy with it.]";
const CUT_OFF: &str = "[This call was cut off.]";

/// The results of the calls in a conversation's last message, if it's a reply with some: those that
/// `finished`, and `why` there's none for the others.
pub(super) fn open_results(
    last: &Message,
    finished: &[(String, Vec<Block>, bool)],
    why: &str,
) -> Vec<(String, Vec<Block>, bool)> {
    let blocks = last.content.as_array().filter(|_| last.role == "assistant");
    blocks
        .into_iter()
        .flatten()
        .filter(|block| block["type"] == "tool_use")
        .filter_map(|block| block["id"].as_str())
        .map(|id| {
            let result = finished.iter().find(|(finished, ..)| finished == id).cloned();
            result.unwrap_or_else(|| (id.to_owned(), vec![Block::text(why)], false))
        })
        .collect()
}

/// Where a session is. While a run goes on it's at that run, whatever that does meanwhile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum At {
    Run(u64),
    Idle {
        /// Its last message.
        message: Option<i64>,
        provider: String,
        model: String,
        approvals: String,
    },
}

/// What a branch starts with.
pub struct Trunk {
    session: i64,
    pub at: At,
    pub setup: Arc<Setup>,
    /// For an auto model: whose model has read the conversation.
    pub tier: Option<Tier>,
    /// Empty for a session that nothing was said in.
    pub messages: Vec<ProviderMessage>,
}

impl At {
    /// Where the session is now, answering with `model`.
    pub async fn of(context: &Context, session: &Session, model: &ModelChoice) -> Result<Self, ApiError> {
        if let Some(run) = context.runs.number(session.id) {
            return Ok(Self::Run(run));
        }
        Ok(Self::Idle {
            message: Self::last_message(&context.db, session.id).await?,
            provider: model.provider.clone().unwrap_or_default(),
            model: model.model.clone().unwrap_or_default(),
            approvals: session.approvals.clone(),
        })
    }

    /// The session's last message.
    pub async fn last_message(db: &SqlitePool, session: i64) -> Result<Option<i64>, ApiError> {
        Ok(sqlx::query_scalar("SELECT MAX(id) FROM messages WHERE session_id = ?")
            .bind(session)
            .fetch_one(db)
            .await?)
    }
}

impl Trunk {
    /// The conversation of the user's session, which is `at` there. The run that goes on isn't
    /// disturbed: its calls without a result yet get one that says so.
    pub async fn of(
        context: &Context,
        user: User,
        session: &Session,
        model: &ModelChoice,
        at: At,
    ) -> Result<Self, String> {
        let run = context.runs.active.lock().unwrap().get(&session.id).cloned();
        let setup = match run.as_ref().and_then(|run| run.setup.get()) {
            Some(setup) => Arc::clone(setup),
            None => {
                let (Some(provider), Some(model)) = (&model.provider, &model.model) else {
                    return Err("choose a model for the session".into());
                };
                let who = Who::of(session);
                Arc::new(Setup::new(context, who, user.0, provider, model).await)
            }
        };
        // Before the messages: results that are stored in between are in those.
        let finished = run
            .as_ref()
            .map(|run| run.progress.lock().unwrap().results.clone())
            .unwrap_or_default();
        let failed = |err: ApiError| {
            tracing::error!(?err, session = session.id, "couldn't read the messages to branch from");
            "couldn't read the session's messages"
        };
        let mut conn = context.db.acquire().await.map_err(|err| failed(err.into()))?;
        let stored = sessions::load_conversation(&mut conn, session.id).await.map_err(failed)?;
        drop(conn);
        let why = if run.is_some() { UNFINISHED } else { CUT_OFF };
        Self::from_stored(context, session, at, setup, &stored, &finished, why).await
    }

    /// The conversation `stored` of a session that no run goes on in.
    pub(super) async fn idle(
        context: &Context,
        session: &Session,
        at: At,
        setup: Arc<Setup>,
        stored: &[Message],
    ) -> Result<Self, String> {
        Self::from_stored(context, session, at, setup, stored, &[], CUT_OFF).await
    }

    /// The conversation `stored`, whose last calls have the results that `finished`, and `why` there's
    /// none for the others.
    async fn from_stored(
        context: &Context,
        session: &Session,
        at: At,
        setup: Arc<Setup>,
        stored: &[Message],
        finished: &[(String, Vec<Block>, bool)],
        why: &str,
    ) -> Result<Self, String> {
        let mut images = Loader::new(context.tools.api(), setup.vision);
        let mut messages = provider_messages(stored, &mut images)
            .await
            .map_err(|err| format!("a stored message couldn't be read: {err}"))?;
        let open = stored.last().map(|last| open_results(last, finished, why)).unwrap_or_default();
        if !open.is_empty() {
            messages.push(results_message(&mut images, &open).await?);
        }
        let routing = Routing::of(
            context.providers.routes(),
            &setup.provider,
            &setup.model,
            session.id,
            session.parent_id,
            session.branch_at.is_some(),
        );
        let tier = routing.await.map(|_| match session.parent_id {
            Some(_) if session.branch_at.is_none() => Tier::SIDE,
            _ => session.phase.as_deref().and_then(Tier::parse).unwrap_or(Tier::FIRST),
        });
        Ok(Self { session: session.id, at, setup, tier, messages })
    }

    /// The request of a branch called `name` (by [`Self::branch_name`]), which goes on with `added`.
    pub fn request(
        &self,
        name: String,
        added: &[ProviderMessage],
        effort: Option<Effort>,
    ) -> MessagesRequest {
        let mut messages = self.messages.clone();
        for message in added {
            match messages.last_mut() {
                // As in the session itself.
                Some(last) if last.role == message.role => {
                    last.content.extend(message.content.iter().cloned());
                }
                _ => messages.push(message.clone()),
            }
        }
        MessagesRequest {
            model: self.setup.model.clone(),
            effort,
            system: Some(self.setup.system.clone()),
            messages,
            tools: self.setup.toolset.definitions(),
            session: Some(name),
            branch_of: (!self.messages.is_empty()).then(|| conversation_name(self.session)),
        }
    }

    /// What the provider knows a branch as.
    pub fn branch_name(&self, branch: &str) -> String {
        format!("{}-{branch}", conversation_name(self.session))
    }
}
