//! The settings page's API: every model with how it's doing, and downloading, cancelling and
//! removing them.

use axum::{
    Json, Router,
    extract::{FromRequestParts, Path, State},
    http::{StatusCode, request::Parts},
    routing::{delete, get, post},
};
use serde::Serialize;

use crate::{AppState, catalog::Spec, error::Refused, store::{NotRemoved, Status}};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/models", get(list))
        .route("/models/{id}", delete(remove))
        .route("/models/{id}/download", post(download).delete(cancel))
}

#[derive(Serialize)]
struct ModelView {
    id: &'static str,
    name: &'static str,
    hint: &'static str,
    /// Whether it recognizes speech; the others only help one that does.
    recognizes: bool,
    /// In bytes, like the others.
    download_size: u64,
    memory: u64,
    /// `absent`, `downloading`, `unpacking` or `ready`.
    status: &'static str,
    /// While it's downloading.
    #[serde(skip_serializing_if = "Option::is_none")]
    downloaded: Option<u64>,
    /// Why the last download failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

async fn list(_user: User, State(state): State<AppState>) -> Json<Vec<ModelView>> {
    let view = |spec: &'static Spec| {
        let (status, downloaded, error) = match state.store.status(spec) {
            Status::Absent { error } => ("absent", None, error),
            Status::Downloading { done } => ("downloading", Some(done), None),
            Status::Unpacking => ("unpacking", None, None),
            Status::Ready => ("ready", None, None),
        };
        ModelView {
            id: spec.id,
            name: spec.name,
            hint: spec.hint,
            recognizes: spec.is_recognizer(),
            download_size: spec.download_size(),
            memory: spec.memory,
            status,
            downloaded,
            error,
        }
    };
    Json(state.store.specs().iter().map(view).collect())
}

/// Starts it, and answers right away.
async fn download(
    _user: User,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, Refused> {
    state.store.download(find(&state, &id)?);
    Ok(StatusCode::ACCEPTED)
}

async fn cancel(
    _user: User,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, Refused> {
    state.store.cancel(find(&state, &id)?);
    Ok(StatusCode::NO_CONTENT)
}

/// Also while it's used: whoever it listens to is told.
async fn remove(
    _user: User,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode, Refused> {
    let spec = find(&state, &id)?;
    let removed = state.store.remove(spec);
    state.worker.forget(spec);
    removed.map_err(|err| match err {
        NotRemoved::Downloading => Refused(
            StatusCode::CONFLICT,
            "the model is being downloaded: cancel its download instead".into(),
        ),
        NotRemoved::Files(err) => {
            tracing::error!(%err, model = spec.id, "couldn't delete a model's files");
            Refused(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("couldn't delete all of the model's files: {err}"),
            )
        }
    })?;
    Ok(StatusCode::NO_CONTENT)
}

fn find(state: &AppState, id: &str) -> Result<&'static Spec, Refused> {
    state
        .store
        .find(id)
        .ok_or_else(|| Refused(StatusCode::NOT_FOUND, format!("unknown model {id:?}")))
}

/// Models are managed by people: a call must carry a user, as the system's proxy names them in
/// `X-Brxsys-User`. A package's call made for a user (marked `X-Brxsys-For-User`) isn't the user
/// in person.
struct User;

/// Set by the system on a package's call made for a user.
const MADE_FOR_USER: &str = "x-brxsys-for-user";

impl<S: Send + Sync> FromRequestParts<S> for User {
    type Rejection = Refused;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Refused> {
        if parts.headers.contains_key(MADE_FOR_USER) {
            Err(Refused(
                StatusCode::FORBIDDEN,
                "a package's call made for a user can't act as the user here".into(),
            ))
        } else if parts.headers.contains_key("x-brxsys-user") {
            Ok(Self)
        } else {
            Err(Refused(
                StatusCode::UNAUTHORIZED,
                "a signed-in user is required".into(),
            ))
        }
    }
}
