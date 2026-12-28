//! Search over all pages, by words and by meaning, and its settings. What it looks in is made and
//! kept up to date by [`index`].

mod index;
mod provider;
mod query;
mod split;
#[cfg(test)]
mod tests;

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard},
    time::Instant,
};

use axum::{Json, Router, extract::State, http::StatusCode, routing::get};
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;

use crate::{
    AppState,
    error::{ApiError, Body, Query},
    user::{Author, Reader},
};
use index::{IndexModel, Trouble};
pub use index::start;
#[cfg(test)]
pub use index::sync;
pub use provider::Providers;
pub use query::{Found, search as find};

#[derive(Clone)]
pub struct Search(Arc<Inner>);

pub struct Inner {
    providers: Providers,
    /// Another model was chosen.
    chosen: Notify,
    /// The pages were split: there may be new passages to embed, for either index's task.
    split: [Notify; 2],
    /// By index, while its passages can't be embedded.
    troubles: Mutex<HashMap<i64, Trouble>>,
    /// The last query that couldn't be embedded, and why.
    failed: Mutex<Option<(Instant, String)>>,
}

impl Search {
    pub fn new(providers: Providers) -> Self {
        Self(Arc::new(Inner {
            providers,
            chosen: Notify::new(),
            split: [Notify::new(), Notify::new()],
            troubles: Mutex::default(),
            failed: Mutex::default(),
        }))
    }
}

impl std::ops::Deref for Search {
    type Target = Inner;

    fn deref(&self) -> &Inner {
        &self.0
    }
}

impl Inner {
    fn troubles(&self) -> MutexGuard<'_, HashMap<i64, Trouble>> {
        self.troubles.lock().unwrap()
    }
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/search", get(search))
        .route("/search/settings", get(settings).put(choose))
}

#[derive(Deserialize)]
struct SearchQuery {
    #[serde(default)]
    q: String,
    limit: Option<usize>,
}

async fn search(
    _: Reader,
    State(state): State<AppState>,
    Query(SearchQuery { q, limit }): Query<SearchQuery>,
) -> Result<Json<query::Found>, ApiError> {
    let limit = limit.unwrap_or(10).clamp(1, 50);
    Ok(Json(query::search(&state, &q, limit).await?))
}

/// What the settings page shows.
#[derive(Serialize)]
struct Settings {
    /// Every installed package that offers models.
    providers: Vec<ProviderView>,
    /// The model chosen; none when search is only by words.
    model: Option<IndexModel>,
    /// How many passages are indexed by meaning with it, and how many there are.
    done: i64,
    total: i64,
    /// Whether search still uses the index from before the model was chosen, and that one's model.
    replacing: bool,
    until_then: Option<IndexModel>,
    /// What keeps search by meaning from working now, or the providers from being listed.
    problem: Option<String>,
}

#[derive(Serialize)]
struct ProviderView {
    id: String,
    models: Vec<ModelView>,
    /// Why it didn't say its models.
    problem: Option<String>,
}

#[derive(Serialize)]
struct ModelView {
    id: String,
    name: String,
}

async fn settings(
    _: Reader,
    State(state): State<AppState>,
) -> Result<Json<Settings>, ApiError> {
    let listed = state.search.providers.list().await;
    let mut tx = state.db.begin().await?;
    let indexes = index::indexes(&mut tx).await?;
    let active = indexes.first().ok_or_else(|| ApiError::internal("no search index"))?;
    let chosen = indexes.last().unwrap_or(active);
    let model = chosen.model();
    let (done, total) = index::progress(&mut tx, chosen.id).await?;
    let problem = match (&listed, &model) {
        (Err(why), _) => Some(format!("The embedding models can't be listed: {why}.")),
        (_, None) => None,
        (Ok(providers), Some(model)) => gone(model, providers).or_else(|| {
            let troubles = state.search.troubles();
            Some(format!("{}.", troubles.get(&chosen.id)?.why))
        }),
    };
    Ok(Json(Settings {
        providers: listed
            .unwrap_or_default()
            .into_iter()
            .map(|provider| {
                let (models, problem) = match provider.models {
                    Ok(models) => (models, None),
                    Err(why) => (Vec::new(), Some(why)),
                };
                ProviderView {
                    id: provider.id,
                    models: models
                        .into_iter()
                        .map(|model| ModelView {
                            id: model.id,
                            name: model.name,
                        })
                        .collect(),
                    problem,
                }
            })
            .collect(),
        model,
        done,
        total,
        replacing: chosen.id != active.id,
        until_then: active.model().filter(|_| chosen.id != active.id),
        problem,
    }))
}

/// Why a model can't be used, as its provider has it now.
fn gone(model: &IndexModel, providers: &[provider::Provider]) -> Option<String> {
    let IndexModel { provider, name, .. } = model;
    let Some(listed) = providers.iter().find(|listed| listed.id == *provider) else {
        return Some(format!("{provider}, which {name} is from, isn't installed."));
    };
    match &listed.models {
        Err(why) => Some(format!("{why}.")),
        Ok(models) if models.iter().any(|other| other.id == model.id) => None,
        Ok(_) => Some(format!(
            "{provider} doesn't have {name} any more. Download it again there, or choose another model."
        )),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    /// `null` to search only by words. It can't be left out: serde takes a missing `Option` for
    /// `null`, unless the field has a function of its own.
    #[serde(deserialize_with = "Option::deserialize")]
    model: Option<ChosenModel>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChosenModel {
    provider: String,
    id: String,
}

async fn choose(
    _: Author,
    State(state): State<AppState>,
    Body(Choice { model }): Body<Choice>,
) -> Result<StatusCode, ApiError> {
    let chosen = match model {
        None => None,
        Some(ChosenModel { provider, id }) => {
            let providers = state.search.providers.list().await.map_err(ApiError::Conflict)?;
            let listed = providers
                .into_iter()
                .find(|listed| listed.id == provider)
                .ok_or_else(|| {
                    ApiError::BadRequest(format!("no package {provider:?} offers embedding models"))
                })?;
            let model = listed
                .models
                .map_err(ApiError::Conflict)?
                .into_iter()
                .find(|model| model.id == id)
                .ok_or_else(|| {
                    ApiError::BadRequest(format!("{provider} has no model {id:?} that's ready"))
                })?;
            Some((provider, model))
        }
    };
    index::choose(&state, chosen).await?;
    Ok(StatusCode::NO_CONTENT)
}
