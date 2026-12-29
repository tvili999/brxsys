//! The agent's own settings, the same for every user: the subagent limits (see `agents.rs`), how
//! long temporary sessions are kept (see `sessions::remove_expired`), the model new sessions start
//! with (see `automations::choose_model` and the chat page), whether they work in branches (see
//! `runs/side_job.rs`), the voice panel's model (see `voice.rs`) and
//! what turns speech into text there (see `stt.rs`).
//! Any signed-in user may read and change them, as the system tells packages who the user is but not
//! whether they're an admin.

use axum::{Json, Router, extract::State, routing::get};
use brxsys_provider_api::Effort;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{FromRow, SqlitePool};

use crate::{
    AppState, error::ApiError, providers::Provider, sessions::ModelChoice, stt, user::User,
};

/// The limits' names, as the API takes them, with the least and the most each may be.
const FIELDS: [(&str, i64, i64); 3] = [
    ("max_subagents_per_session", 1, i64::MAX),
    ("max_subagents", 1, i64::MAX),
    ("temporary_session_days", 1, 90),
];

/// The settings that aren't limits: models, each an object or null.
const DEFAULT_MODEL: &str = "default_model";
const VOICE_MODEL: &str = "voice_model";
const SPEECH_TO_TEXT: &str = "speech_to_text";
/// The one that's on or off.
const WORK_IN_BRANCHES: &str = "work_in_branches";

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Settings {
    /// How many subagents one session may have running at once.
    pub max_subagents_per_session: i64,
    /// How many subagents may run at once in all.
    pub max_subagents: i64,
    /// How many days a session that isn't saved is kept without activity.
    pub temporary_session_days: i64,
    /// The model new sessions start with, for everyone, unless one is asked for; null for none, when
    /// they start with the model their user used last. Kept while its provider doesn't offer it,
    /// and skipped meanwhile. Its effort is null for the model's default.
    pub default_model: Option<ModelChoice>,
    /// The model of the voice panel, for everyone; null for the small model of the session's
    /// provider, at its lowest effort. Its effort is null for the model's default.
    pub voice_model: Option<ModelChoice>,
    /// What turns speech into text in the voice panel, for everyone; null for the browser's own
    /// recognizer. Kept while its provider isn't there: the panel then says so.
    pub speech_to_text: Option<Recognizer>,
    /// Whether new sessions work in branches, for everyone, unless they say otherwise.
    pub work_in_branches: bool,
}

/// A model of a speech-to-text provider (see `stt.rs`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Recognizer {
    /// The package's name.
    pub provider: String,
    pub model: String,
}

#[derive(FromRow)]
struct Row {
    max_subagents_per_session: i64,
    max_subagents: i64,
    temporary_session_days: i64,
    default_provider: Option<String>,
    default_model: Option<String>,
    default_effort: Option<String>,
    voice_provider: Option<String>,
    voice_model: Option<String>,
    voice_effort: Option<String>,
    stt_provider: Option<String>,
    stt_model: Option<String>,
    work_in_branches: bool,
}

/// A model as `PATCH /settings` takes it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WantedModel {
    provider: String,
    model: String,
    #[serde(default)]
    effort: Option<String>,
}

pub fn router() -> Router<AppState> {
    Router::new().route("/settings", get(show).patch(update))
}

/// The settings as they are now.
pub async fn load(db: &SqlitePool) -> Result<Settings, ApiError> {
    let row: Row = sqlx::query_as(
        "SELECT max_subagents_per_session, max_subagents, temporary_session_days,
                default_provider, default_model, default_effort,
                voice_provider, voice_model, voice_effort, stt_provider, stt_model,
                work_in_branches
         FROM settings WHERE id = 1",
    )
    .fetch_one(db)
    .await?;
    let choice = |provider: Option<String>, model: Option<String>, effort| {
        (provider.is_some() && model.is_some()).then_some(ModelChoice {
            provider,
            model,
            effort,
        })
    };
    Ok(Settings {
        max_subagents_per_session: row.max_subagents_per_session,
        max_subagents: row.max_subagents,
        temporary_session_days: row.temporary_session_days,
        default_model: choice(row.default_provider, row.default_model, row.default_effort),
        voice_model: choice(row.voice_provider, row.voice_model, row.voice_effort),
        speech_to_text: row
            .stt_provider
            .zip(row.stt_model)
            .map(|(provider, model)| Recognizer { provider, model }),
        work_in_branches: row.work_in_branches,
    })
}

async fn show(_user: User, State(state): State<AppState>) -> Result<Json<Settings>, ApiError> {
    Ok(Json(load(&state.db).await?))
}

/// Changes the settings given; the others stay. Each limit is a whole number of at least 1, the
/// days from 1 to 90; the default and the voice model ones a provider offers now (with an effort
/// the model takes, or none), or null for none; the speech recognizer likewise; working in
/// branches is on or off. A bad value or an unknown field is a 400, and changes nothing.
async fn update(
    _user: User,
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> Result<Json<Settings>, ApiError> {
    let Some(fields) = body.as_object() else {
        return Err(ApiError::BadRequest(
            "expected an object of settings".into(),
        ));
    };
    if let Some(unknown) = fields
        .keys()
        .find(|key| {
            ![DEFAULT_MODEL, VOICE_MODEL, SPEECH_TO_TEXT, WORK_IN_BRANCHES].contains(&key.as_str())
                && !FIELDS.iter().any(|(name, ..)| name == key)
        })
    {
        return Err(ApiError::BadRequest(format!(
            "there's no setting called {unknown}"
        )));
    }
    let value = |name: &str| {
        let (_, min, max) = FIELDS.iter().find(|(field, ..)| *field == name).unwrap();
        match fields.get(name) {
            None => Ok(None),
            Some(value) => match value.as_i64() {
                Some(value) if (*min..=*max).contains(&value) => Ok(Some(value)),
                _ if *max == i64::MAX => Err(ApiError::BadRequest(format!(
                    "{name} must be a whole number of at least {min}"
                ))),
                _ => Err(ApiError::BadRequest(format!(
                    "{name} must be a whole number from {min} to {max}"
                ))),
            },
        }
    };
    let per_session = value("max_subagents_per_session")?;
    let total = value("max_subagents")?;
    let days = value("temporary_session_days")?;
    let work_in_branches = match fields.get(WORK_IN_BRANCHES) {
        None => None,
        Some(Value::Bool(on)) => Some(*on),
        Some(_) => {
            return Err(ApiError::BadRequest(format!(
                "{WORK_IN_BRANCHES} must be true or false"
            )));
        }
    };
    let default_model = wanted_model(&state, DEFAULT_MODEL, fields.get(DEFAULT_MODEL)).await?;
    let voice_model = wanted_model(&state, VOICE_MODEL, fields.get(VOICE_MODEL)).await?;
    let speech_to_text = match fields.get(SPEECH_TO_TEXT) {
        None => None,
        Some(value) => Some(wanted_recognizer(&state, value).await?),
    };
    let mut tx = state.db.begin().await?;
    if let Some(choice) = default_model {
        sqlx::query(
            "UPDATE settings SET default_provider = ?, default_model = ?, default_effort = ?
             WHERE id = 1",
        )
        .bind(choice.provider)
        .bind(choice.model)
        .bind(choice.effort)
        .execute(&mut *tx)
        .await?;
    }
    if let Some(choice) = voice_model {
        sqlx::query(
            "UPDATE settings SET voice_provider = ?, voice_model = ?, voice_effort = ?
             WHERE id = 1",
        )
        .bind(choice.provider)
        .bind(choice.model)
        .bind(choice.effort)
        .execute(&mut *tx)
        .await?;
    }
    if let Some(choice) = speech_to_text {
        let (provider, model) = choice.map(|c| (c.provider, c.model)).unzip();
        sqlx::query("UPDATE settings SET stt_provider = ?, stt_model = ? WHERE id = 1")
            .bind(provider)
            .bind(model)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query(
        "UPDATE settings SET
             max_subagents_per_session = COALESCE(?, max_subagents_per_session),
             max_subagents = COALESCE(?, max_subagents),
             temporary_session_days = COALESCE(?, temporary_session_days),
             work_in_branches = COALESCE(?, work_in_branches)
         WHERE id = 1",
    )
    .bind(per_session)
    .bind(total)
    .bind(days)
    .bind(work_in_branches)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(load(&state.db).await?))
}

/// The model a change sets the setting `name` to: `None` to leave it, an empty choice for null.
async fn wanted_model(
    state: &AppState,
    name: &str,
    value: Option<&Value>,
) -> Result<Option<ModelChoice>, ApiError> {
    let wanted = match value {
        None => return Ok(None),
        Some(Value::Null) => return Ok(Some(ModelChoice::default())),
        Some(value) => WantedModel::deserialize(value).map_err(|_| {
            ApiError::BadRequest(format!(
                "{name} must be null or an object of provider, model and effort"
            ))
        })?,
    };
    let providers = state.providers.list().await;
    offered(&providers, &wanted).map(Some)
}

/// The speech recognizer a change chooses, if its provider offers it now; `None` for the browser's.
async fn wanted_recognizer(
    state: &AppState,
    value: &Value,
) -> Result<Option<Recognizer>, ApiError> {
    let Some(wanted) = Option::<Recognizer>::deserialize(value).map_err(|_| {
        ApiError::BadRequest(format!(
            "{SPEECH_TO_TEXT} must be null or an object of provider and model"
        ))
    })?
    else {
        return Ok(None);
    };
    let providers = stt::list(state.providers.system_api()).await;
    let Some(found) = providers.iter().find(|p| p.id == wanted.provider) else {
        return Err(ApiError::BadRequest(format!(
            "there's no speech-to-text provider {} with a model now",
            wanted.provider
        )));
    };
    if !found.models.iter().any(|model| model.id == wanted.model) {
        let ids: Vec<&str> = found.models.iter().map(|model| &*model.id).collect();
        return Err(ApiError::BadRequest(format!(
            "{} has no model {}; its models are: {}",
            found.name,
            wanted.model,
            ids.join(", ")
        )));
    }
    Ok(Some(wanted))
}

/// The model wanted, if a provider offers it now: the provider has the model, and the
/// model takes the effort (none, or empty, for the model's default).
fn offered(providers: &[Provider], wanted: &WantedModel) -> Result<ModelChoice, ApiError> {
    let WantedModel {
        provider,
        model,
        effort,
    } = wanted;
    let Some(found) = providers.iter().find(|p| p.id == *provider) else {
        return Err(ApiError::BadRequest(format!(
            "there's no model provider {provider} now"
        )));
    };
    let Some(found_model) = found.models.iter().find(|m| m.id == *model) else {
        let ids: Vec<&str> = found.models.iter().map(|m| &*m.id).collect();
        return Err(ApiError::BadRequest(format!(
            "{} has no model {model}; its models are: {}",
            found.name,
            ids.join(", ")
        )));
    };
    let effort = match effort.as_deref().map(str::trim).filter(|e| !e.is_empty()) {
        None => None,
        Some(effort) => {
            let efforts: Vec<&str> = found_model.efforts.iter().map(|e| e.as_str()).collect();
            if !Effort::parse(effort).is_some_and(|e| found_model.efforts.contains(&e)) {
                return Err(ApiError::BadRequest(match efforts.is_empty() {
                    true => format!("{} takes no effort", found_model.name),
                    false => format!(
                        "{} has no effort {effort}; its efforts are: {}",
                        found_model.name,
                        efforts.join(", ")
                    ),
                }));
            }
            Some(effort.to_owned())
        }
    };
    Ok(ModelChoice {
        provider: Some(found.id.clone()),
        model: Some(found_model.id.clone()),
        effort,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    /// Changed limits outlast a restart: opening the db again (and running the migrations) keeps
    /// them rather than going back to the defaults.
    #[tokio::test]
    async fn survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.db");
        let pool = db::open(&path).await.unwrap();
        assert_eq!(
            load(&pool).await.unwrap(),
            Settings {
                max_subagents_per_session: 3,
                max_subagents: 6,
                temporary_session_days: 3,
                default_model: None,
                voice_model: None,
                speech_to_text: None,
                work_in_branches: false,
            }
        );
        sqlx::query(
            "UPDATE settings SET max_subagents_per_session = 1, max_subagents = 9, \
             temporary_session_days = 30, default_provider = 'p', default_model = 'm', \
             voice_provider = 'p', voice_model = 'v', voice_effort = 'low', \
             stt_provider = 's', stt_model = 'r', work_in_branches = 1",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool.close().await;

        let pool = db::open(&path).await.unwrap();
        assert_eq!(
            load(&pool).await.unwrap(),
            Settings {
                max_subagents_per_session: 1,
                max_subagents: 9,
                temporary_session_days: 30,
                default_model: Some(ModelChoice {
                    provider: Some("p".into()),
                    model: Some("m".into()),
                    effort: None,
                }),
                voice_model: Some(ModelChoice {
                    provider: Some("p".into()),
                    model: Some("v".into()),
                    effort: Some("low".into()),
                }),
                speech_to_text: Some(Recognizer {
                    provider: "s".into(),
                    model: "r".into(),
                }),
                work_in_branches: true,
            }
        );
        pool.close().await;
    }

    /// A default model is taken only as a provider offers it, with an effort its model takes.
    #[test]
    fn takes_only_offered_defaults() {
        let model = |id: &str, efforts: Vec<Effort>| brxsys_provider_api::Model {
            id: id.into(),
            name: id.to_uppercase(),
            efforts,
            default_effort: None,
            small: false,
            context_window: None,
            hint: None,
            vision: false,
        };
        let providers = [Provider {
            auto_models: Vec::new(),
            id: "p".into(),
            name: "P".into(),
            dev: false,
            models: vec![
                model("deep", vec![Effort::Low, Effort::High]),
                model("plain", vec![]),
            ],
        }];
        let wanted = |provider: &str, model: &str, effort: Option<&str>| WantedModel {
            provider: provider.into(),
            model: model.into(),
            effort: effort.map(Into::into),
        };
        let chosen = |provider: &str, model: &str, effort: Option<&str>| ModelChoice {
            provider: Some(provider.into()),
            model: Some(model.into()),
            effort: effort.map(Into::into),
        };
        assert_eq!(
            offered(&providers, &wanted("p", "deep", Some("high"))).unwrap(),
            chosen("p", "deep", Some("high"))
        );
        assert_eq!(
            offered(&providers, &wanted("p", "deep", None)).unwrap(),
            chosen("p", "deep", None)
        );
        assert_eq!(
            offered(&providers, &wanted("p", "plain", Some(" "))).unwrap(),
            chosen("p", "plain", None)
        );
        let refused = |wanted: WantedModel| match offered(&providers, &wanted) {
            Err(ApiError::BadRequest(message)) => message,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            refused(wanted("q", "deep", None)),
            "there's no model provider q now"
        );
        assert_eq!(
            refused(wanted("p", "gone", None)),
            "P has no model gone; its models are: deep, plain"
        );
        assert_eq!(
            refused(wanted("p", "deep", Some("max"))),
            "DEEP has no effort max; its efforts are: low, high"
        );
        assert_eq!(
            refused(wanted("p", "deep", Some("unknown"))),
            "DEEP has no effort unknown; its efforts are: low, high"
        );
        assert_eq!(
            refused(wanted("p", "plain", Some("low"))),
            "PLAIN takes no effort"
        );
    }
}
