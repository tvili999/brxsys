mod address;
mod store;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, put},
};
use serde::{Deserialize, Serialize};
use serde_json::json;

pub use store::Store;

use crate::user::User;

const MAX_NAME: usize = 1000;

pub fn router(store: Store) -> Router {
    Router::new()
        .route("/api/favorites", get(list).put(add).delete(remove))
        .route("/api/favorites/known", put(follow))
        .with_state(Arc::new(store))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, sqlx::FromRow)]
pub struct Favorite {
    address: String,
    name: String,
    group: String,
    added_at: i64,
}

#[derive(Deserialize)]
pub struct Project {
    address: String,
    name: String,
    group: String,
}

impl Project {
    fn check(self) -> Result<Self, Problem> {
        if self.name.trim().is_empty() || self.name.len().max(self.group.len()) > MAX_NAME {
            return Err(Problem::Wrong("That isn’t a project’s name."));
        }
        let address = plain(&self.address)?;
        Ok(Self { address, ..self })
    }
}

fn plain(address: &str) -> Result<String, Problem> {
    address::plain(address).ok_or(Problem::Wrong("That isn’t a project’s address."))
}

enum Problem {
    Wrong(&'static str),
    Gone,
    Database(sqlx::Error),
}

impl From<sqlx::Error> for Problem {
    fn from(error: sqlx::Error) -> Self {
        Self::Database(error)
    }
}

impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        let (status, error) = match self {
            Self::Wrong(error) => (StatusCode::BAD_REQUEST, error),
            Self::Gone => (
                StatusCode::NOT_FOUND,
                "This project isn’t a favorite any more.",
            ),
            Self::Database(error) => {
                tracing::error!(%error, "the favorites failed");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Something went wrong in the Repos package. Its log says what.",
                )
            }
        };
        (status, Json(json!({ "error": error }))).into_response()
    }
}

async fn list(
    User(user): User,
    State(store): State<Arc<Store>>,
) -> Result<Json<Vec<Favorite>>, Problem> {
    Ok(Json(store.list(user).await?))
}

#[derive(Deserialize)]
struct Adding {
    #[serde(flatten)]
    project: Project,
    added_at: Option<i64>,
}

async fn add(
    User(user): User,
    State(store): State<Arc<Store>>,
    Json(Adding { project, added_at }): Json<Adding>,
) -> Result<Json<Favorite>, Problem> {
    let added = store.add(user, &project.check()?, added_at).await?;
    Ok(Json(added))
}

#[derive(Deserialize)]
struct Following {
    from: String,
    #[serde(flatten)]
    project: Project,
}

async fn follow(
    User(user): User,
    State(store): State<Arc<Store>>,
    Json(Following { from, project }): Json<Following>,
) -> Result<Json<Favorite>, Problem> {
    let followed = store
        .follow(user, &plain(&from)?, &project.check()?)
        .await?;
    followed.map(Json).ok_or(Problem::Gone)
}

#[derive(Deserialize)]
struct Removing {
    address: String,
}

async fn remove(
    User(user): User,
    State(store): State<Arc<Store>>,
    Query(Removing { address }): Query<Removing>,
) -> Result<StatusCode, Problem> {
    store.remove(user, &plain(&address)?).await?;
    Ok(StatusCode::NO_CONTENT)
}
