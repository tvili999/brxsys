//! Making the UIs and keeping them. Each UI in a chat is a row of its own, with the design it shows:
//! the code a model wrote. A design is used again for every request with the same key by its user,
//! and is never changed: when one breaks with some data, that UI gets a new design, and the UIs it
//! works in stay as they are.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
    time::Instant,
};

use brxsys_provider_api::Role;
use sqlx::{FromRow, SqlitePool};
use uuid::Uuid;

use crate::{
    models::{Models, message},
    request::Request,
};

/// How many times a UI that breaks is written again before it counts as failed.
const MAX_FIXES: i64 = 2;
/// How much of an error in a UI the model gets, in characters.
const MAX_ERROR_CHARS: usize = 1_000;

type Lock = Arc<tokio::sync::Mutex<()>>;

#[derive(Clone)]
pub struct Maker {
    db: SqlitePool,
    models: Models,
    /// How many bytes there are of the UIs being written, by the UI's id.
    progress: Arc<Mutex<HashMap<i64, usize>>>,
    /// One for each user and key being made, so of two equal requests the second uses what the
    /// first gets.
    locks: Arc<Mutex<HashMap<(i64, String), Lock>>>,
}

#[derive(FromRow)]
pub struct Ui {
    id: i64,
    user_id: i64,
    description: String,
    input: String,
    key: String,
    pub state: String,
    pub design_id: Option<i64>,
    pub fixes: i64,
    pub error: Option<String>,
}

/// What broke in a UI, for the model to write it again.
struct Broken {
    html: String,
    error: String,
}

impl Maker {
    /// The UIs that were being made when the package stopped can only be tried again.
    pub async fn start(db: SqlitePool, models: Models) -> sqlx::Result<Self> {
        sqlx::query(
            "UPDATE uis SET state = 'failed', error = 'the package was restarted in the middle'
             WHERE state = 'making'",
        )
        .execute(&db)
        .await?;
        Ok(Self {
            db,
            models,
            progress: Arc::default(),
            locks: Arc::default(),
        })
    }

    /// Keeps a UI for `user` and starts making it, unless there's a design for it already. Returns
    /// the reference it's asked for by.
    pub async fn create(&self, user: i64, request: &Request) -> sqlx::Result<String> {
        let reference = Uuid::new_v4().to_string();
        let key = request.key();
        let design = self.design_for(user, &key).await?;
        let ui: Ui = sqlx::query_as(
            "INSERT INTO uis (reference, user_id, description, input, key, state, design_id)
             VALUES (?, ?, ?, ?, ?, ?, ?) RETURNING *",
        )
        .bind(&reference)
        .bind(user)
        .bind(&request.description)
        .bind(request.input.to_string())
        .bind(key)
        .bind(if design.is_some() { "ready" } else { "making" })
        .bind(design)
        .fetch_one(&self.db)
        .await?;
        if design.is_none() {
            self.spawn(ui, None);
        }
        Ok(reference)
    }

    /// A UI, if it was made for `user`.
    pub async fn find(&self, user: i64, reference: &str) -> sqlx::Result<Option<Ui>> {
        sqlx::query_as("SELECT * FROM uis WHERE reference = ? AND user_id = ?")
            .bind(reference)
            .bind(user)
            .fetch_optional(&self.db)
            .await
    }

    pub async fn html(&self, design: i64) -> sqlx::Result<String> {
        sqlx::query_scalar("SELECT html FROM designs WHERE id = ?")
            .bind(design)
            .fetch_one(&self.db)
            .await
    }

    /// How many bytes there are of a UI that's being written.
    pub fn written(&self, ui: &Ui) -> usize {
        let progress = self.progress.lock().unwrap_or_else(PoisonError::into_inner);
        progress.get(&ui.id).copied().unwrap_or_default()
    }

    /// The design `ui` shows failed when it ran: has it written again, or gives up after the last
    /// time. A design that isn't shown any more was reported before, e.g. by another tab.
    pub async fn broken(&self, ui: &Ui, design: i64, error: &str) -> sqlx::Result<()> {
        let error: String = error.chars().take(MAX_ERROR_CHARS).collect();
        let changed: Option<Ui> = sqlx::query_as(
            "UPDATE uis SET state = iif(fixes < ?1, 'making', 'failed'),
                            error = iif(fixes < ?1, NULL, 'it still doesn''t work after ' || fixes
                                        || ' corrections: ' || ?2),
                            fixes = min(fixes + 1, ?1)
             WHERE id = ?3 AND state = 'ready' AND design_id = ?4 RETURNING *",
        )
        .bind(MAX_FIXES)
        .bind(&error)
        .bind(ui.id)
        .bind(design)
        .fetch_optional(&self.db)
        .await?;
        let Some(ui) = changed else {
            return Ok(());
        };
        sqlx::query("UPDATE designs SET broken = 1 WHERE id = ?")
            .bind(design)
            .execute(&self.db)
            .await?;
        if ui.state == "making" {
            let html = self.html(design).await?;
            self.spawn(ui, Some(Broken { html, error }));
        }
        Ok(())
    }

    /// Makes a UI that failed from the beginning. One that didn't fail, or is tried again already,
    /// is left alone.
    pub async fn retry(&self, ui: &Ui) -> sqlx::Result<()> {
        let changed: Option<Ui> = sqlx::query_as(
            "UPDATE uis SET state = 'making', design_id = NULL, fixes = 0, error = NULL
             WHERE id = ? AND state = 'failed' RETURNING *",
        )
        .bind(ui.id)
        .fetch_optional(&self.db)
        .await?;
        if let Some(ui) = changed {
            self.spawn(ui, None);
        }
        Ok(())
    }

    /// The newest design for `key` that isn't known to be broken.
    async fn design_for(&self, user: i64, key: &str) -> sqlx::Result<Option<i64>> {
        sqlx::query_scalar(
            "SELECT id FROM designs WHERE user_id = ? AND key = ? AND NOT broken
             ORDER BY id DESC LIMIT 1",
        )
        .bind(user)
        .bind(key)
        .fetch_optional(&self.db)
        .await
    }

    fn spawn(&self, ui: Ui, broken: Option<Broken>) {
        let this = self.clone();
        tokio::spawn(async move {
            let result = this.design(&ui, broken).await;
            let (state, design, error) = match result {
                Ok(design) => ("ready", Some(design), None),
                Err(error) => {
                    tracing::warn!(ui = ui.id, error, "couldn't make a UI");
                    ("failed", None, Some(error))
                }
            };
            let kept = sqlx::query(
                "UPDATE uis SET state = ?, design_id = coalesce(?, design_id), error = ? WHERE id = ?",
            )
            .bind(state)
            .bind(design)
            .bind(error)
            .bind(ui.id)
            .execute(&this.db)
            .await;
            if let Err(err) = kept {
                tracing::error!(%err, ui = ui.id, "couldn't keep how making a UI went");
            }
            this.set_progress(ui.id, None);
        });
    }

    /// A design for `ui`: one that another UI got meanwhile, or a new one.
    async fn design(&self, ui: &Ui, broken: Option<Broken>) -> Result<i64, String> {
        let failed = |err: sqlx::Error| {
            tracing::error!(%err, ui = ui.id, "the database failed");
            "the package couldn't keep it".to_owned()
        };
        let lock = self.lock(ui);
        let _held = lock.lock().await;
        if let Some(design) = self.design_for(ui.user_id, &ui.key).await.map_err(failed)? {
            return Ok(design);
        }

        let request = Request {
            description: ui.description.clone(),
            input: serde_json::from_str(&ui.input).unwrap_or_default(),
        };
        let mut messages = vec![message(Role::User, request.message())];
        if let Some(Broken { html, error }) = broken {
            messages.push(message(Role::Assistant, html));
            let text = format!("It failed when it ran: {error}\nReply with the whole corrected fragment.");
            messages.push(message(Role::User, text));
        }
        let started = Instant::now();
        let progress = |bytes| self.set_progress(ui.id, Some(bytes));
        let written = self.models.write(messages, progress).await?;
        let took = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
        tracing::info!(ui = ui.id, model = written.model, took_ms = took, "made a UI");
        let usage = written.usage;
        let tokens = |count: u64| i64::try_from(count).unwrap_or(i64::MAX);
        sqlx::query_scalar(
            "INSERT INTO designs (user_id, key, html, provider, model, effort, input_tokens,
                                  output_tokens, took_ms)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(ui.user_id)
        .bind(&ui.key)
        .bind(written.html)
        .bind(written.provider)
        .bind(written.model)
        .bind(written.effort)
        .bind(tokens(usage.context().saturating_sub(usage.output)))
        .bind(tokens(usage.output))
        .bind(took)
        .fetch_one(&self.db)
        .await
        .map_err(failed)
    }

    fn lock(&self, ui: &Ui) -> Lock {
        let mut locks = self.locks.lock().unwrap_or_else(PoisonError::into_inner);
        // Those nobody holds or waits for any more.
        locks.retain(|_, lock| Arc::strong_count(lock) > 1);
        Arc::clone(locks.entry((ui.user_id, ui.key.clone())).or_default())
    }

    fn set_progress(&self, ui: i64, bytes: Option<usize>) {
        let mut progress = self.progress.lock().unwrap_or_else(PoisonError::into_inner);
        match bytes {
            Some(bytes) => _ = progress.insert(ui, bytes),
            None => _ = progress.remove(&ui),
        }
    }
}
