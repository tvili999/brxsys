//! The watch page's API: which packages it works with, and the agent sessions of each environment.
//! A new session is started in the agent for the signed-in user with a note naming the environment
//! and the skill, and remembered here by environment, so the page can go on with it later. One the
//! user deleted in the agent is forgotten when the list notices.

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::get,
};
use futures_util::future::join_all;
use serde::Serialize;

use crate::{
    AppState,
    error::ApiError,
    system::{self, Desktop, ENVIRONMENT_LABEL},
    user::User,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/setup", get(setup))
        .route("/environments/{name}/sessions", get(list).post(start))
}

#[derive(Serialize)]
struct Setup {
    /// The agent's package, when it's installed.
    agent: Option<String>,
    /// The environments' core package, when it's installed.
    environment: Option<String>,
    /// Why the packages couldn't be looked up.
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

/// The packages the page needs, as installed: the page says what's missing.
async fn setup(_user: User, State(state): State<AppState>) -> Json<Setup> {
    let (agent, environment) = tokio::join!(
        state.system.has_package(&state.agent.package),
        state.system.find_package(ENVIRONMENT_LABEL),
    );
    let error = [agent.as_ref().err(), environment.as_ref().err()]
        .into_iter()
        .flatten()
        .next()
        .cloned();
    Json(Setup {
        agent: agent.unwrap_or(false).then(|| state.agent.package.clone()),
        environment: environment.unwrap_or_default(),
        error,
    })
}

#[derive(Serialize)]
struct Session {
    /// The agent's id of the session.
    id: i64,
    /// When it was started here.
    created_at: String,
    /// A reply is on the way.
    running: bool,
    /// Its run waits for the user to approve a call.
    waiting: bool,
}

/// Environment names as the environments' core has them.
fn check_name(name: &str) -> Result<(), ApiError> {
    let valid = name.len() <= 63
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if valid {
        Ok(())
    } else {
        Err(ApiError::BadRequest(
            "environment names are lowercase letters, digits and dashes".into(),
        ))
    }
}

/// The environment's sessions, newest first, as the agent has them now. Those the agent no longer
/// has are forgotten.
async fn list(
    user: User,
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> Result<Json<Vec<Session>>, ApiError> {
    check_name(&name)?;
    let rows: Vec<(i64, String)> = sqlx::query_as(
        "SELECT session_id, created_at FROM sessions
         WHERE user_id = ? AND environment = ? ORDER BY id DESC",
    )
    .bind(user.0)
    .bind(&name)
    .fetch_all(&state.db)
    .await?;
    let statuses = join_all(rows.iter().map(|(id, _)| state.agent.status(user.0, *id))).await;
    let mut sessions = Vec::new();
    for ((id, created_at), status) in rows.into_iter().zip(statuses) {
        match status.map_err(ApiError::Unavailable)? {
            Some(status) => sessions.push(Session {
                id,
                created_at,
                running: status.running,
                waiting: status.waiting,
            }),
            None => {
                tracing::info!(
                    session = id,
                    environment = name,
                    "forgetting a deleted session"
                );
                sqlx::query("DELETE FROM sessions WHERE user_id = ? AND session_id = ?")
                    .bind(user.0)
                    .bind(id)
                    .execute(&state.db)
                    .await?;
            }
        }
    }
    Ok(Json(sessions))
}

/// What the session is told before the user's first message: a note, which starts no run.
pub fn note(environment: &str, package: &str) -> String {
    format!(
        "This session works on the environment `{environment}`, which has a desktop: the user \
         watches its screen next to this chat, on the computer-use page. Work there (`environment: \
         \"{environment}\"` in the environment tools) unless the user says otherwise. Before \
         doing anything on it, read the skill `{package}/computer-use` with skill_view and follow \
         it."
    )
}

/// Starts a session on the environment for the user, and remembers it: 201 with the session. The
/// environment must be there with a desktop. Starts come one at a time, and one that had to wait
/// while another started a session for the same user and environment gets that one (200), so a
/// double click or a retry makes no second session.
async fn start(
    user: User,
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> Result<(StatusCode, Json<Session>), ApiError> {
    check_name(&name)?;
    // What was remembered last when the call came: a session started after it, meanwhile, is ours.
    let arrived: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(id), 0) FROM sessions")
        .fetch_one(&state.db)
        .await?;
    let core = state
        .system
        .find_package(ENVIRONMENT_LABEL)
        .await
        .map_err(ApiError::Unavailable)?
        .ok_or_else(|| ApiError::Unavailable("the environment package isn't installed".into()))?;
    match state
        .system
        .desktop(&core, &name)
        .await
        .map_err(ApiError::Unavailable)?
    {
        Desktop::Yes => {}
        Desktop::No => {
            return Err(ApiError::BadRequest(format!("{name} has no desktop")));
        }
        Desktop::Missing => {
            return Err(ApiError::NotFound(format!(
                "there's no environment called {name}"
            )));
        }
    }
    let _starting = state.starting.lock().await;
    let meanwhile: Option<(i64, String)> = sqlx::query_as(
        "SELECT session_id, created_at FROM sessions
         WHERE user_id = ? AND environment = ? AND id > ? ORDER BY id DESC LIMIT 1",
    )
    .bind(user.0)
    .bind(&name)
    .bind(arrived)
    .fetch_optional(&state.db)
    .await?;
    if let Some((id, created_at)) = meanwhile {
        return Ok((
            StatusCode::OK,
            Json(Session {
                id,
                created_at,
                running: false,
                waiting: false,
            }),
        ));
    }
    let id = state
        .agent
        .start(user.0, &name, &note(&name, &system::package()))
        .await
        .map_err(ApiError::Unavailable)?;
    let created_at: String = sqlx::query_scalar(
        "INSERT INTO sessions (user_id, environment, session_id) VALUES (?, ?, ?)
         RETURNING created_at",
    )
    .bind(user.0)
    .bind(&name)
    .bind(id)
    .fetch_one(&state.db)
    .await?;
    tracing::info!(
        session = id,
        environment = name,
        user = user.0,
        "started a session"
    );
    Ok((
        StatusCode::CREATED,
        Json(Session {
            id,
            created_at,
            running: false,
            waiting: false,
        }),
    ))
}
