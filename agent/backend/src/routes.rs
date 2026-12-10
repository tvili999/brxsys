//! Model routes: a named, ordered list of provider models, e.g. "Opus" = the subscription's Opus,
//! then the same model on an API key. A session, subagent or automation picks a route like a model
//! (provider [`ROUTES`], model the route's id), and its runs go to the route's active entry.
//!
//! When a provider says its usage limit is reached (see `brxsys_provider_api::ErrorKind`), the
//! agent remembers it until its reset time. While the active entry's provider is limited, every
//! run on the route stops with an error saying so. The route never goes on by itself: a user
//! chooses to continue on the next entry (it may bill per token, and starts with a cold prompt
//! cache), here in the API, which the agent's tools can't reach (see `brx::refuse_own_calls`).
//! When the first entry's limit has reset, the route goes back to it.
//!
//! The limits and the active entries are kept in memory: after a restart, the first run that hits
//! a limit again sets it again.
//!
//! Auto models (see `router.rs`), which pick one of their routes per request, are kept in the same
//! table and listed as models of the same provider; the routes here are the others.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::{AppState, error::ApiError, user::User};

/// The provider id routes are listed under, and sessions store.
pub const ROUTES: &str = "routes";
pub(crate) const MAX_NAME_CHARS: usize = 64;
const MAX_ID_LEN: usize = 128;
const MAX_ENTRIES: usize = 8;
/// How long a limit whose reset time the provider didn't say holds.
const UNKNOWN_RESET_SECS: u64 = 30 * 60;
const MAX_REASON_CHARS: usize = 300;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub provider: String,
    pub model: String,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Route {
    pub id: i64,
    pub name: String,
    pub entries: Vec<Entry>,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    name: String,
    entries: String,
}

impl Row {
    fn route(self) -> Route {
        Route {
            id: self.id,
            name: self.name,
            entries: serde_json::from_str(&self.entries).unwrap_or_default(),
        }
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct Limit {
    pub provider: String,
    /// What the provider said.
    pub reason: String,
    /// When the provider is tried again, in Unix seconds.
    pub resets_at: u64,
    /// Whether `resets_at` is what the provider said, or a guess.
    pub reset_known: bool,
}

#[derive(Default)]
struct Tracked {
    /// The entry each route's runs go to, by route id; the first when not there.
    active: HashMap<i64, usize>,
    /// The providers at their usage limit.
    limits: HashMap<String, Limit>,
}

#[derive(Clone)]
pub struct Routes {
    pub(crate) db: SqlitePool,
    state: Arc<Mutex<Tracked>>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// Unix seconds as HH:MM, UTC.
fn clock(secs: u64) -> String {
    let day = secs % 86_400;
    format!("{:02}:{:02}", day / 3600, day % 3600 / 60)
}

impl Routes {
    pub fn new(db: SqlitePool) -> Self {
        Self {
            db,
            state: Arc::default(),
        }
    }

    pub async fn all(&self) -> Result<Vec<Route>, sqlx::Error> {
        let rows: Vec<Row> = sqlx::query_as("SELECT id, name, entries FROM routes WHERE tiers IS NULL ORDER BY name")
            .fetch_all(&self.db)
            .await?;
        Ok(rows.into_iter().map(Row::route).collect())
    }

    /// The route a model id of the [`ROUTES`] provider names.
    pub async fn find(&self, model: &str) -> Option<Route> {
        let id: i64 = model.parse().ok()?;
        let row: Option<Row> =
            sqlx::query_as("SELECT id, name, entries FROM routes WHERE id = ? AND tiers IS NULL")
                .bind(id)
                .fetch_optional(&self.db)
                .await
                .inspect_err(|err| tracing::warn!(?err, "couldn't read a route"))
                .ok()?;
        row.map(Row::route)
    }

    /// The state, with the limits that have reset gone, and each route back on its first entry
    /// once that entry's provider is free again.
    fn state(&self, routes: &[Route]) -> std::sync::MutexGuard<'_, Tracked> {
        let mut state = self.state.lock().unwrap();
        let now = now();
        state.limits.retain(|provider, limit| {
            let keep = limit.resets_at > now;
            if !keep {
                tracing::info!(provider, "a usage limit has reset");
            }
            keep
        });
        let Tracked { active, limits } = &mut *state;
        active.retain(|id, index| {
            *index > 0
                && routes
                    .iter()
                    .find(|route| route.id == *id)
                    .and_then(|route| route.entries.first())
                    .is_some_and(|first| limits.contains_key(&first.provider))
        });
        state
    }

    /// A provider's usage limit is reached. `resets_at` is in Unix seconds, if it said. Returns
    /// whether the limit is new: a provider's runs all report it, and only the first is news.
    pub fn note_limit(&self, provider: &str, reason: &str, resets_at: Option<u64>) -> bool {
        let now = now();
        let known = resets_at.filter(|&at| at > now);
        let reason: String = reason.trim().chars().take(MAX_REASON_CHARS).collect();
        let limit = Limit {
            provider: provider.to_owned(),
            reason: if reason.is_empty() {
                "the provider gave no details".into()
            } else {
                reason
            },
            resets_at: known.unwrap_or(now + UNKNOWN_RESET_SECS),
            reset_known: known.is_some(),
        };
        let mut state = self.state.lock().unwrap();
        // A limit that has reset is gone, so reaching it again is new.
        state.limits.retain(|_, old| old.resets_at > now);
        let new = !state.limits.contains_key(provider);
        // A known reset time isn't replaced by a guess.
        match state.limits.get(provider) {
            Some(old) if old.reset_known && !limit.reset_known => {}
            _ => {
                if new {
                    tracing::warn!(provider, reason = %limit.reason, resets_at = limit.resets_at, "a provider's usage limit is reached");
                }
                state.limits.insert(provider.to_owned(), limit);
            }
        }
        new
    }

    /// The entry the route's runs go to now, limit or not.
    pub fn active(&self, route: &Route) -> Option<Entry> {
        let state = self.state(std::slice::from_ref(route));
        let index = state.active.get(&route.id).copied().unwrap_or(0);
        route.entries.get(index).cloned()
    }

    /// The entry to answer with, or why the route is stopped.
    pub fn resolve(&self, route: &Route) -> Result<Entry, String> {
        let state = self.state(std::slice::from_ref(route));
        let index = state.active.get(&route.id).copied().unwrap_or(0);
        let Some(entry) = route.entries.get(index) else {
            return Err(format!("the route “{}” has no entries", route.name));
        };
        match state.limits.get(&entry.provider) {
            None => Ok(entry.clone()),
            Some(limit) => Err(stopped(route, index, limit)),
        }
    }

    /// Continues the route on its next entry, until its first entry's limit resets.
    fn advance(&self, route: &Route) -> Result<(), ApiError> {
        let mut state = self.state(std::slice::from_ref(route));
        let index = state.active.get(&route.id).copied().unwrap_or(0);
        if !state.limits.contains_key(&route.entries[index].provider) {
            return Err(ApiError::Conflict(
                "the route's current entry isn't at its usage limit".into(),
            ));
        }
        if index + 1 >= route.entries.len() {
            return Err(ApiError::Conflict("the route has no next entry".into()));
        }
        state.active.insert(route.id, index + 1);
        tracing::warn!(
            route = route.name,
            entry = index + 1,
            "continuing a route on its next entry"
        );
        Ok(())
    }

    fn view(&self, route: Route) -> RouteView {
        let state = self.state(std::slice::from_ref(&route));
        let active = state.active.get(&route.id).copied().unwrap_or(0);
        let limits = route
            .entries
            .iter()
            .filter_map(|entry| state.limits.get(&entry.provider).cloned())
            .collect();
        let stopped = route
            .entries
            .get(active)
            .and_then(|entry| state.limits.get(&entry.provider))
            .map(|limit| stopped(&route, active, limit));
        RouteView {
            route,
            active,
            limits,
            stopped,
        }
    }
}

/// What every stopped run on the route says.
fn stopped(route: &Route, index: usize, limit: &Limit) -> String {
    let when = if limit.reset_known {
        format!("It resets at {} UTC", clock(limit.resets_at))
    } else {
        format!(
            "Its reset time is unknown; it's tried again at {} UTC",
            clock(limit.resets_at)
        )
    };
    let next = match route.entries.get(index + 1) {
        Some(next) => format!(
            "To go on before then with {} / {} (it may bill per token, and the conversation \
             starts with a cold prompt cache), choose Continue for this route in the agent's \
             settings.",
            next.provider, next.model
        ),
        None => "The route has no next entry to go on with.".into(),
    };
    format!(
        "Stopped: the usage limit of {} is reached ({}). {when}; until then every run on the \
         route “{}” stops here. {next}",
        limit.provider, limit.reason, route.name
    )
}

#[derive(Serialize)]
struct RouteView {
    #[serde(flatten)]
    route: Route,
    /// The index of the entry runs go to.
    active: usize,
    /// The limits reached among the entries' providers.
    limits: Vec<Limit>,
    /// Why runs are stopped, while the active entry is at its limit.
    stopped: Option<String>,
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/routes", get(list).post(create))
        .route("/routes/{id}", axum::routing::put(update).delete(remove))
        .route("/routes/{id}/continue", post(continue_on).delete(go_back))
}

#[derive(Deserialize)]
struct Body {
    name: String,
    entries: Vec<Entry>,
}

/// Whether a trimmed name will do for a route or an auto model.
pub(crate) fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= MAX_NAME_CHARS
        && !name.chars().any(char::is_control)
}

fn validate(body: Body) -> Result<(String, String), ApiError> {
    let name = body.name.trim().to_owned();
    let id = |value: &str| {
        !value.is_empty() && value.len() <= MAX_ID_LEN && !value.chars().any(char::is_control)
    };
    let valid = valid_name(&name)
        && !body.entries.is_empty()
        && body.entries.len() <= MAX_ENTRIES
        && body
            .entries
            .iter()
            .all(|entry| id(&entry.provider) && id(&entry.model) && entry.provider != ROUTES);
    if !valid {
        return Err(ApiError::BadRequest(format!(
            "a route needs a name of up to {MAX_NAME_CHARS} characters and 1 to {MAX_ENTRIES} entries of a provider and a model (not another route)"
        )));
    }
    let entries = serde_json::to_string(&body.entries).map_err(ApiError::internal)?;
    Ok((name, entries))
}

/// Routes and auto models share their names, as models of one provider.
pub(crate) fn name_taken(err: sqlx::Error) -> ApiError {
    match &err {
        sqlx::Error::Database(db) if db.is_unique_violation() => {
            ApiError::Conflict("a route or an auto model with that name exists".into())
        }
        _ => err.into(),
    }
}

async fn list(
    _user: User,
    State(state): State<AppState>,
) -> Result<Json<Vec<RouteView>>, ApiError> {
    let routes = state.providers.routes().all().await?;
    let routes_state = state.providers.routes();
    Ok(Json(
        routes
            .into_iter()
            .map(|route| routes_state.view(route))
            .collect(),
    ))
}

async fn create(
    _user: User,
    State(state): State<AppState>,
    Json(body): Json<Body>,
) -> Result<(StatusCode, Json<RouteView>), ApiError> {
    let (name, entries) = validate(body)?;
    let routes = state.providers.routes();
    let id: i64 =
        sqlx::query_scalar("INSERT INTO routes (name, entries) VALUES (?, ?) RETURNING id")
            .bind(name)
            .bind(entries)
            .fetch_one(&routes.db)
            .await
            .map_err(name_taken)?;
    let route = routes
        .find(&id.to_string())
        .await
        .ok_or(ApiError::NotFound)?;
    Ok((StatusCode::CREATED, Json(routes.view(route))))
}

async fn update(
    _user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<Body>,
) -> Result<Json<RouteView>, ApiError> {
    let (name, entries) = validate(body)?;
    let routes = state.providers.routes();
    let done =
        sqlx::query("UPDATE routes SET name = ?, entries = ? WHERE id = ? AND tiers IS NULL")
            .bind(name)
            .bind(entries)
            .bind(id)
            .execute(&routes.db)
            .await
            .map_err(name_taken)?;
    if done.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    routes.state.lock().unwrap().active.remove(&id);
    let route = routes
        .find(&id.to_string())
        .await
        .ok_or(ApiError::NotFound)?;
    Ok(Json(routes.view(route)))
}

async fn remove(
    _user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let routes = state.providers.routes();
    // An auto model's tier would be left without a route.
    let users = routes.used_by(id).await?;
    if !users.is_empty() {
        return Err(ApiError::Conflict(format!(
            "the route is used by the auto models {}",
            users.join(", ")
        )));
    }
    let done = sqlx::query("DELETE FROM routes WHERE id = ? AND tiers IS NULL")
        .bind(id)
        .execute(&routes.db)
        .await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    routes.state.lock().unwrap().active.remove(&id);
    Ok(StatusCode::NO_CONTENT)
}

/// A user's choice to go on with the route's next entry.
async fn continue_on(
    _user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<RouteView>, ApiError> {
    let routes = state.providers.routes();
    let route = routes
        .find(&id.to_string())
        .await
        .ok_or(ApiError::NotFound)?;
    routes.advance(&route)?;
    Ok(Json(routes.view(route)))
}

/// Back to the first entry, e.g. to try it again before its reset time.
async fn go_back(
    _user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<RouteView>, ApiError> {
    let routes = state.providers.routes();
    let route = routes
        .find(&id.to_string())
        .await
        .ok_or(ApiError::NotFound)?;
    if let Some(first) = route.entries.first() {
        routes.state.lock().unwrap().limits.remove(&first.provider);
    }
    routes.state.lock().unwrap().active.remove(&id);
    Ok(Json(routes.view(route)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route() -> Route {
        Route {
            id: 1,
            name: "Opus".into(),
            entries: vec![
                Entry {
                    provider: "claude-code".into(),
                    model: "claude-opus-5-5".into(),
                },
                Entry {
                    provider: "anthropic".into(),
                    model: "claude-opus-5-5".into(),
                },
            ],
        }
    }

    async fn routes() -> (Routes, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::open(&dir.path().join("state.db")).await.unwrap();
        (Routes::new(db), dir)
    }

    #[tokio::test]
    async fn a_limit_stops_the_route_until_a_user_continues() {
        let (routes, _dir) = routes().await;
        let route = route();
        assert_eq!(routes.resolve(&route).unwrap().provider, "claude-code");

        let resets = now() + 3600;
        assert!(routes.note_limit("claude-code", "You've hit your limit", Some(resets)));
        let stopped = routes.resolve(&route).unwrap_err();
        assert!(stopped.contains("You've hit your limit"), "{stopped}");
        assert!(stopped.contains(&clock(resets)), "{stopped}");
        assert!(stopped.contains("anthropic / claude-opus-5-5"), "{stopped}");
        assert_eq!(routes.view(route.clone()).stopped, Some(stopped));

        // A later report without a time keeps the known one.
        assert!(!routes.note_limit("claude-code", "again", None));
        assert_eq!(routes.view(route.clone()).limits[0].resets_at, resets);

        routes.advance(&route).unwrap();
        assert_eq!(routes.resolve(&route).unwrap().provider, "anthropic");
        // Nothing after the last entry.
        assert!(routes.advance(&route).is_err());

        // At the reset, back to the first.
        routes
            .state
            .lock()
            .unwrap()
            .limits
            .get_mut("claude-code")
            .unwrap()
            .resets_at = now() - 1;
        assert_eq!(routes.resolve(&route).unwrap().provider, "claude-code");
    }

    #[tokio::test]
    async fn only_a_limited_entry_can_be_left() {
        let (routes, _dir) = routes().await;
        let route = route();
        assert!(routes.advance(&route).is_err());
        routes.note_limit("claude-code", "", None);
        assert!(!routes.view(route.clone()).limits[0].reset_known);
        routes.advance(&route).unwrap();
        assert_eq!(routes.active(&route).unwrap().provider, "anthropic");
    }

    #[test]
    fn validates_routes() {
        let body = |name: &str, entries: Vec<(&str, &str)>| Body {
            name: name.into(),
            entries: entries
                .into_iter()
                .map(|(provider, model)| Entry {
                    provider: provider.into(),
                    model: model.into(),
                })
                .collect(),
        };
        assert!(validate(body(" Opus ", vec![("a", "m")])).is_ok());
        assert!(validate(body("", vec![("a", "m")])).is_err());
        assert!(validate(body("x", vec![])).is_err());
        assert!(validate(body("x", vec![("routes", "1")])).is_err());
        assert!(validate(body("x", vec![("a", "")])).is_err());
    }
}
