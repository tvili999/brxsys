//! The API of the package's own pages: the servers.

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post, put},
};
use serde::Deserialize;

use crate::{
    AppState, address,
    error::{Body, Refusal},
    store::{Saved, Server},
    user::User,
};

const MAX_NAME: usize = 100;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/servers", get(list).post(add))
        .route("/servers/test", post(test))
        .route("/servers/{id}", put(change).delete(remove))
}

async fn list(_user: User, State(state): State<AppState>) -> Result<Json<Vec<Server>>, Refusal> {
    Ok(Json(state.store.servers().await?))
}

#[derive(Deserialize)]
struct Form {
    name: String,
    address: String,
}

impl Form {
    /// The name and the address as they're stored.
    fn check(&self, state: &AppState) -> Result<(String, String), Refusal> {
        let wrong = |error: String| Err(Refusal::new(StatusCode::BAD_REQUEST, error));
        let name = cleaned(&self.name);
        if name.is_empty() {
            return wrong("Give the server a name.".into());
        }
        if name.chars().count() > MAX_NAME {
            return wrong(format!("Give a name of at most {MAX_NAME} letters."));
        }
        Ok((name, checked(&self.address, state)?))
    }
}

/// A name without what can't be seen: control characters, and those that turn the text around it.
fn cleaned(name: &str) -> String {
    let unseen = |letter: &char| {
        letter.is_control()
            || matches!(
                letter,
                '\u{61c}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{feff}'
            )
            || matches!(letter, '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}')
    };
    let spaced = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let seen: String = spaced.chars().filter(|letter| !unseen(letter)).collect();
    seen.trim().to_owned()
}

fn checked(address: &str, state: &AppState) -> Result<String, Refusal> {
    address::server(address, state.allow_http)
        .map_err(|error| Refusal::new(StatusCode::BAD_REQUEST, error))
}

fn answer(saved: Saved) -> Result<StatusCode, Refusal> {
    match saved {
        Saved::Yes => Ok(StatusCode::NO_CONTENT),
        Saved::Missing => Err(Refusal::no_server()),
        Saved::Taken => Err(Refusal::new(
            StatusCode::CONFLICT,
            "There’s already a server with this address.",
        )),
    }
}

async fn add(
    _user: User,
    State(state): State<AppState>,
    Body(form): Body<Form>,
) -> Result<StatusCode, Refusal> {
    let (name, address) = form.check(&state)?;
    answer(state.store.add(&name, &address).await?)
}

async fn change(
    _user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Body(form): Body<Form>,
) -> Result<StatusCode, Refusal> {
    let (name, address) = form.check(&state)?;
    answer(state.store.change(id, &name, &address).await?)
}

async fn remove(
    _user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, Refusal> {
    state.store.remove(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Tested {
    address: String,
}

async fn test(
    _user: User,
    State(state): State<AppState>,
    Body(tested): Body<Tested>,
) -> Result<StatusCode, Refusal> {
    let address = checked(&tested.address, &state)?;
    match state.gitlab.test(&address).await {
        Ok(()) => Ok(StatusCode::NO_CONTENT),
        Err(failure) => Err(Refusal::new(failure.status(), failure.says(&address))),
    }
}
