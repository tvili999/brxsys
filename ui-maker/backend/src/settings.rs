//! Which model each level uses, and how much it was used: what the package's settings page shows and
//! changes. They're the same for everyone.

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, put},
};
use brxsys_provider_api::{Effort, Model};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, SqlitePool};

use crate::{
    error::ApiError,
    level::Level,
    models::{Models, Picked, Provider, pick},
    user::User,
};

#[derive(Clone)]
pub struct Settings {
    db: SqlitePool,
    models: Models,
}

/// The model the user chose for a level.
#[derive(Clone, Debug, FromRow, Serialize)]
pub struct Chosen {
    pub provider: String,
    pub model: String,
    /// The model's name when it was chosen, for when it isn't there any more.
    pub name: String,
    pub effort: Option<String>,
}

/// What a level's model wrote in the last 30 days, for every user.
#[derive(Default, FromRow, Serialize)]
struct Usage {
    /// Corrections and fixes count too. A UI that's used again doesn't.
    uis: i64,
    input_tokens: i64,
    output_tokens: i64,
}

impl Settings {
    pub fn new(db: SqlitePool, models: Models) -> Self {
        Self { db, models }
    }

    pub async fn chosen(&self, level: Level) -> sqlx::Result<Option<Chosen>> {
        sqlx::query_as("SELECT provider, model, name, effort FROM level_models WHERE level = ?")
            .bind(level)
            .fetch_optional(&self.db)
            .await
    }

    async fn choose(&self, level: Level, chosen: &Chosen) -> sqlx::Result<()> {
        sqlx::query(
            "INSERT OR REPLACE INTO level_models (level, provider, model, name, effort)
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(level)
        .bind(&chosen.provider)
        .bind(&chosen.model)
        .bind(&chosen.name)
        .bind(&chosen.effort)
        .execute(&self.db)
        .await
        .map(drop)
    }

    async fn use_default(&self, level: Level) -> sqlx::Result<()> {
        sqlx::query("DELETE FROM level_models WHERE level = ?")
            .bind(level)
            .execute(&self.db)
            .await
            .map(drop)
    }

    async fn usage(&self, level: Level) -> sqlx::Result<Usage> {
        sqlx::query_as(
            "SELECT count(*) AS uis, coalesce(sum(input_tokens), 0) AS input_tokens,
                    coalesce(sum(output_tokens), 0) AS output_tokens
             FROM designs
             WHERE level = ? AND created_at >= strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-30 days')",
        )
        .bind(level)
        .fetch_one(&self.db)
        .await
    }
}

/// The settings page's API, under `/api`.
pub fn api() -> Router<Settings> {
    Router::new()
        .route("/settings", get(view))
        .route("/settings/{level}", put(choose).delete(use_default))
}

#[derive(Serialize)]
struct View {
    levels: Vec<LevelView>,
    providers: Vec<ProviderView>,
}

#[derive(Serialize)]
struct LevelView {
    level: Level,
    /// The name of the model it uses by default.
    preferred: &'static str,
    /// What the user chose; null for the default.
    chosen: Option<Chosen>,
    /// The model the next UI gets.
    uses: Option<Uses>,
    /// Why there's none.
    problem: Option<String>,
    usage: Usage,
}

#[derive(Serialize)]
struct Uses {
    provider: String,
    name: String,
    effort: Option<Effort>,
    /// It's used because the default isn't there.
    stands_in: bool,
}

#[derive(Serialize)]
struct ProviderView {
    id: String,
    name: String,
    dev: bool,
    models: Vec<ModelView>,
    /// Why its models aren't known.
    problem: Option<String>,
}

#[derive(Serialize)]
struct ModelView {
    id: String,
    name: String,
    hint: Option<String>,
    efforts: Vec<Effort>,
    default_effort: Option<Effort>,
}

impl From<Provider> for ProviderView {
    fn from(Provider { id, dev, list }: Provider) -> Self {
        let (name, models, problem) = match list {
            Ok(list) => (list.name, list.models, None),
            Err(problem) => (id.clone(), Vec::new(), Some(problem)),
        };
        let models = models.into_iter().map(ModelView::from).collect();
        Self { id, name, dev, models, problem }
    }
}

impl From<Model> for ModelView {
    fn from(model: Model) -> Self {
        let known = |effort: &Effort| *effort != Effort::Unknown;
        Self {
            id: model.id,
            name: model.name,
            hint: model.hint,
            efforts: model.efforts.into_iter().filter(known).collect(),
            default_effort: model.default_effort.filter(known),
        }
    }
}

async fn view(_: User, State(settings): State<Settings>) -> Result<Json<View>, ApiError> {
    let providers = settings.models.providers(None).await;
    let mut levels = Vec::new();
    for level in Level::ALL {
        let chosen = settings.chosen(level).await?;
        let picked = providers
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|providers| pick(level, chosen.as_ref(), providers));
        let (uses, problem) = match picked {
            Ok(Picked { provider, model, effort }) => {
                let uses = Uses {
                    provider: provider.name().to_owned(),
                    name: model.name.clone(),
                    effort,
                    stands_in: chosen.is_none() && model.id != level.preferred().id,
                };
                (Some(uses), None)
            }
            Err(problem) => (None, Some(problem)),
        };
        levels.push(LevelView {
            level,
            preferred: level.preferred().name,
            chosen,
            uses,
            problem,
            usage: settings.usage(level).await?,
        });
    }
    let providers = providers.unwrap_or_default().into_iter().map(ProviderView::from).collect();
    Ok(Json(View { levels, providers }))
}

#[derive(Deserialize)]
struct Choice {
    provider: String,
    model: String,
    /// Without it the model's own default is used.
    effort: Option<Effort>,
}

async fn choose(
    _: User,
    State(settings): State<Settings>,
    Path(level): Path<Level>,
    Json(choice): Json<Choice>,
) -> Result<StatusCode, ApiError> {
    let mut chosen = Chosen {
        name: choice.model.clone(),
        provider: choice.provider,
        model: choice.model,
        effort: choice.effort.map(|effort| effort.as_str().to_owned()),
    };
    let providers = settings.models.providers(Some(&chosen.provider)).await;
    let providers = providers.map_err(ApiError::BadRequest)?;
    let picked = pick(level, Some(&chosen), &providers).map_err(ApiError::BadRequest)?;
    if picked.effort != choice.effort {
        return Err(ApiError::BadRequest(format!("{} doesn't have this effort", picked.model.name)));
    }
    chosen.name.clone_from(&picked.model.name);
    settings.choose(level, &chosen).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn use_default(
    _: User,
    State(settings): State<Settings>,
    Path(level): Path<Level>,
) -> Result<StatusCode, ApiError> {
    settings.use_default(level).await?;
    Ok(StatusCode::NO_CONTENT)
}
