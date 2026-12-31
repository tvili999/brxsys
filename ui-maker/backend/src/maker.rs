//! Making the UIs and keeping them. Each UI in a chat is a row of its own, with the design it shows:
//! the code a model wrote. A design is used again for every request with the same key by its user,
//! and is never changed: when one breaks with some data, that UI gets a new design, and the UIs it
//! works in stay as they are. When the user says that something is wrong with one, all the UIs that
//! show it get the new design, and all of them go back when the user does. One that the user answered
//! keeps its design from then on.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
    time::Instant,
};

use brxsys_provider_api::Role;
use sqlx::{FromRow, SqlitePool};
use uuid::Uuid;

use crate::{
    level::Level,
    models::{Models, message},
    request::Request,
    settings::Settings,
};

/// How many times a UI that breaks is written again before it counts as failed.
const MAX_FIXES: i64 = 2;
/// How much of an error in a UI the model gets, in characters.
const MAX_ERROR_CHARS: usize = 1_000;
/// How many errors that a UI had while it was open the model gets.
const MAX_ERRORS: usize = 10;
/// Why a UI wasn't finished when the package stopped.
const RESTARTED: &str = "the package was restarted in the middle";

type Lock = Arc<tokio::sync::Mutex<()>>;

#[derive(Clone)]
pub struct Maker {
    db: SqlitePool,
    models: Models,
    pub settings: Settings,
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
    /// The JSON Schema of the answer, when it takes one.
    output: Option<String>,
    key: String,
    level: Level,
    pub state: String,
    pub design_id: Option<i64>,
    pub fixes: i64,
    pub fixing: bool,
    pub answered: bool,
    pub error: Option<String>,
}

#[derive(FromRow)]
pub struct Design {
    pub html: String,
    /// The one it replaced because the user said that something is wrong with it.
    pub before_id: Option<i64>,
}

/// What a design is written again for.
struct Correction {
    /// The design that's wrong, and its code.
    design: i64,
    html: String,
    /// What the model is told about it.
    said: String,
    /// What going back from the new one shows.
    before: Option<i64>,
    /// The user asked for it: only a new design will do.
    by_user: bool,
}

impl Maker {
    /// The UIs that were being made when the package stopped can only be tried again. Those that were
    /// being fixed are as they were.
    pub async fn start(db: SqlitePool, models: Models) -> sqlx::Result<Self> {
        sqlx::query("UPDATE uis SET fixing = 0, error = ? WHERE fixing")
            .bind(RESTARTED)
            .execute(&db)
            .await?;
        sqlx::query(
            "UPDATE uis SET state = iif(d.before_id IS NULL, 'failed', 'ready'),
                            design_id = coalesce(d.before_id, uis.design_id), error = ?
             FROM uis AS u LEFT JOIN designs AS d ON d.id = u.design_id
             WHERE u.id = uis.id AND uis.state = 'making'",
        )
        .bind(RESTARTED)
        .execute(&db)
        .await?;
        Ok(Self {
            settings: Settings::new(db.clone(), models.clone()),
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
        let design = self.design_for(user, &key, 0).await?;
        let ui: Ui = sqlx::query_as(
            "INSERT INTO uis (reference, user_id, description, input, output, key, level, state,
                              design_id)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING *",
        )
        .bind(&reference)
        .bind(user)
        .bind(&request.description)
        .bind(request.input.to_string())
        .bind(request.output.as_ref().map(ToString::to_string))
        .bind(key)
        .bind(request.level)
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

    pub async fn design(&self, design: i64) -> sqlx::Result<Design> {
        sqlx::query_as("SELECT html, before_id FROM designs WHERE id = ?")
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
        let error = cut(error);
        // A fix the user asked for meanwhile isn't lost: `write` finds it.
        let again: Option<Ui> = sqlx::query_as(
            "UPDATE uis SET state = 'making', fixing = 0, error = NULL, fixes = fixes + 1
             WHERE id = ? AND state = 'ready' AND design_id = ? AND NOT answered AND fixes < ? RETURNING *",
        )
        .bind(ui.id)
        .bind(design)
        .bind(MAX_FIXES)
        .fetch_optional(&self.db)
        .await?;
        if again.is_none() {
            let why = format!("it still doesn't work after {MAX_FIXES} corrections: {error}");
            if !self.give_up(ui.id, "ready", Some(design), &why).await? {
                return Ok(());
            }
        }
        sqlx::query("UPDATE designs SET broken = 1 WHERE id = ?")
            .bind(design)
            .execute(&self.db)
            .await?;
        if let Some(ui) = again {
            let Design { html, before_id } = self.design(design).await?;
            let correction = Correction {
                design,
                html,
                said: format!("It failed when it ran: {error}\nReply with the whole corrected fragment."),
                before: before_id,
                by_user: false,
            };
            self.spawn(ui, Some(correction));
        }
        Ok(())
    }

    /// The user says that something is wrong with the design `ui` shows, maybe `wrong`, and `errors`
    /// is what failed while it was open: has it written again. The UI stays as it is meanwhile. One
    /// that shows another design by now, is being fixed already or is answered is left alone.
    pub async fn fix(&self, ui: &Ui, design: i64, wrong: &str, errors: &[String]) -> sqlx::Result<()> {
        let changed: Option<Ui> = sqlx::query_as(
            "UPDATE uis SET fixing = 1, error = iif(state = 'ready', NULL, error)
             WHERE id = ? AND design_id = ? AND state != 'making' AND NOT fixing AND NOT answered
             RETURNING *",
        )
        .bind(ui.id)
        .bind(design)
        .fetch_optional(&self.db)
        .await?;
        let Some(ui) = changed else {
            return Ok(());
        };
        let correction = Correction {
            design,
            html: self.design(design).await?.html,
            said: complaint(wrong, errors),
            // One that never worked is nothing to go back to.
            before: (ui.state == "ready").then_some(design),
            by_user: true,
        };
        self.spawn(ui, Some(correction));
        Ok(())
    }

    /// The user wants the design back that `design` replaced. As with a fix, that's for all the UIs
    /// that show it, and it isn't used for another one.
    pub async fn go_back(&self, ui: &Ui, design: i64) -> sqlx::Result<()> {
        if ui.design_id != Some(design) || ui.state != "ready" || ui.fixing || ui.answered {
            return Ok(());
        }
        let Some(before) = self.design(design).await?.before_id else {
            return Ok(());
        };
        let mut changes = self.db.begin().await?;
        sqlx::query(
            "UPDATE uis SET design_id = ?, fixes = 0, error = NULL
             WHERE user_id = ? AND design_id = ? AND state = 'ready' AND NOT fixing AND NOT answered",
        )
        .bind(before)
        .bind(ui.user_id)
        .bind(design)
        .execute(&mut *changes)
        .await?;
        sqlx::query("UPDATE designs SET broken = 1 WHERE id = ?")
            .bind(design)
            .execute(&mut *changes)
            .await?;
        changes.commit().await
    }

    /// The user answered `ui` while it showed `design`: that's what it shows from now on, also when it was
    /// being written again meanwhile. Only the first time counts.
    pub async fn answered(&self, ui: &Ui, design: i64) -> sqlx::Result<()> {
        sqlx::query(
            "UPDATE uis SET answered = 1, state = 'ready', design_id = d.id, fixing = 0, error = NULL
             FROM designs AS d
             WHERE uis.id = ? AND NOT uis.answered
                   AND d.id = ? AND d.user_id = uis.user_id AND d.key = uis.key",
        )
        .bind(ui.id)
        .bind(design)
        .execute(&self.db)
        .await
        .map(drop)
    }

    /// Makes a UI that failed from the beginning. One that didn't fail, or is tried again already,
    /// is left alone.
    pub async fn retry(&self, ui: &Ui) -> sqlx::Result<()> {
        let changed: Option<Ui> = sqlx::query_as(
            "UPDATE uis SET state = 'making', design_id = NULL, fixes = 0, error = NULL
             WHERE id = ? AND state = 'failed' AND NOT fixing RETURNING *",
        )
        .bind(ui.id)
        .fetch_optional(&self.db)
        .await?;
        if let Some(ui) = changed {
            self.spawn(ui, None);
        }
        Ok(())
    }

    /// The newest design for `key` that isn't known to be broken, of those made after `after`.
    async fn design_for(&self, user: i64, key: &str, after: i64) -> sqlx::Result<Option<i64>> {
        sqlx::query_scalar(
            "SELECT id FROM designs WHERE user_id = ? AND key = ? AND id > ? AND NOT broken
             ORDER BY id DESC LIMIT 1",
        )
        .bind(user)
        .bind(key)
        .bind(after)
        .fetch_optional(&self.db)
        .await
    }

    fn spawn(&self, ui: Ui, correction: Option<Correction>) {
        let this = self.clone();
        tokio::spawn(async move {
            let result = this.write(&ui, correction.as_ref()).await;
            if let Err(error) = &result {
                tracing::warn!(ui = ui.id, error, "couldn't make a UI");
            }
            let fixed = correction.filter(|correction| correction.by_user);
            let kept = match (result, fixed) {
                (Ok(design), None) => this.show(&ui, design).await,
                (Ok(design), Some(fixed)) => this.replace(&ui, fixed.design, design).await,
                (Err(error), None) => this.give_up(ui.id, "making", ui.design_id, &error).await.map(drop),
                (Err(error), Some(_)) => this.leave(&ui, &error).await,
            };
            if let Err(err) = kept {
                tracing::error!(%err, ui = ui.id, "couldn't keep how making a UI went");
            }
            this.set_progress(ui.id, None);
        });
    }

    async fn show(&self, ui: &Ui, design: i64) -> sqlx::Result<()> {
        sqlx::query(
            "UPDATE uis SET state = 'ready', design_id = ?, error = NULL
             WHERE id = ? AND state = 'making'",
        )
        .bind(design)
        .bind(ui.id)
        .execute(&self.db)
        .await
        .map(drop)
    }

    /// Shows the fix the user asked for, in `ui` and wherever else the design it's for is shown. One
    /// that's being fixed itself waits for its own.
    async fn replace(&self, ui: &Ui, wrong: i64, design: i64) -> sqlx::Result<()> {
        sqlx::query(
            "UPDATE uis SET state = 'ready', design_id = ?, fixing = 0, fixes = 0, error = NULL
             WHERE user_id = ? AND design_id = ? AND state != 'making' AND (id = ? OR NOT fixing)
                   AND NOT answered",
        )
        .bind(design)
        .bind(ui.user_id)
        .bind(wrong)
        .bind(ui.id)
        .execute(&self.db)
        .await
        .map(drop)
    }

    /// The fix the user asked for couldn't be written: the UI stays as it is.
    async fn leave(&self, ui: &Ui, error: &str) -> sqlx::Result<()> {
        sqlx::query("UPDATE uis SET fixing = 0, error = ? WHERE id = ? AND fixing")
            .bind(error)
            .bind(ui.id)
            .execute(&self.db)
            .await
            .map(drop)
    }

    /// A UI in `state` that shows `design` won't get to work: it failed, or when that design was a
    /// fix, it's back to the one before. Returns whether it was still so.
    async fn give_up(&self, ui: i64, state: &str, design: Option<i64>, error: &str) -> sqlx::Result<bool> {
        let before = match design {
            Some(design) => self.design(design).await?.before_id,
            None => None,
        };
        let changed = sqlx::query(
            "UPDATE uis SET state = ?, design_id = ?, fixing = 0, error = ?
             WHERE id = ? AND state = ? AND design_id IS ? AND NOT answered",
        )
        .bind(if before.is_some() { "ready" } else { "failed" })
        .bind(before.or(design))
        .bind(error)
        .bind(ui)
        .bind(state)
        .bind(design)
        .execute(&self.db)
        .await?;
        Ok(changed.rows_affected() > 0)
    }

    /// A design for `ui`: one that another UI got meanwhile, or a new one.
    async fn write(&self, ui: &Ui, correction: Option<&Correction>) -> Result<i64, String> {
        let failed = |err: sqlx::Error| {
            tracing::error!(%err, ui = ui.id, "the database failed");
            "the package couldn't keep it".to_owned()
        };
        let lock = self.lock(ui);
        let _held = lock.lock().await;
        if !correction.is_some_and(|correction| correction.by_user) {
            // Not an older one than what broke: the user may have said that something is wrong with it.
            let after = correction.map_or(0, |correction| correction.design);
            let found = self.design_for(ui.user_id, &ui.key, after).await;
            if let Some(design) = found.map_err(failed)? {
                return Ok(design);
            }
        }

        let request = Request {
            description: ui.description.clone(),
            input: serde_json::from_str(&ui.input).unwrap_or_default(),
            output: ui.output.as_deref().map(|output| serde_json::from_str(output).unwrap_or_default()),
            level: ui.level,
        };
        let mut messages = vec![message(Role::User, request.message())];
        if let Some(Correction { html, said, .. }) = correction {
            messages.push(message(Role::Assistant, html.clone()));
            messages.push(message(Role::User, said.clone()));
        }
        let chosen = self.settings.chosen(ui.level).await.map_err(failed)?;
        let started = Instant::now();
        let progress = |bytes| self.set_progress(ui.id, Some(bytes));
        let written =
            self.models.write(ui.level, chosen.as_ref(), request.system(), messages, progress).await?;
        let took = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
        tracing::info!(ui = ui.id, level = ui.level.as_str(), model = written.model, took_ms = took, "made a UI");
        let usage = written.usage;
        let tokens = |count: u64| i64::try_from(count).unwrap_or(i64::MAX);
        sqlx::query_scalar(
            "INSERT INTO designs (user_id, key, level, html, provider, model, effort, input_tokens,
                                  output_tokens, took_ms, before_id)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(ui.user_id)
        .bind(&ui.key)
        .bind(ui.level)
        .bind(written.html)
        .bind(written.provider)
        .bind(written.model)
        .bind(written.effort)
        .bind(tokens(usage.context().saturating_sub(usage.output)))
        .bind(tokens(usage.output))
        .bind(took)
        .bind(correction.and_then(|correction| correction.before))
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

fn cut(error: &str) -> String {
    error.chars().take(MAX_ERROR_CHARS).collect()
}

/// What a model is told when the user says that something is wrong with a UI.
fn complaint(wrong: &str, errors: &[String]) -> String {
    let mut said = match wrong.trim() {
        "" => "The user says that something is wrong with it, but not what: look for what doesn't work, \
               can't be read or doesn't fit what it's for."
            .to_owned(),
        wrong => format!("The user says that something is wrong with it:\n{wrong}"),
    };
    if !errors.is_empty() {
        said.push_str("\n\nErrors it had while it was open:");
        for error in errors.iter().take(MAX_ERRORS) {
            said.push_str("\n- ");
            said.push_str(&cut(error));
        }
    }
    said.push_str(
        "\n\nCorrect that and leave the rest as it is. What the user says goes before the rules on \
         looks and language. Reply with the whole corrected fragment.",
    );
    said
}
