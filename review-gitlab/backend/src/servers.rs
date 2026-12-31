//! The API of the package's own pages: the servers, and the user's accounts at them.

use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, post, put},
};
use serde::{Deserialize, Serialize};

use crate::{
    AppState, address,
    error::{Body, Path, Refusal},
    gitlab::{Failure, Refused},
    store::{Account, Saved, Server, Token},
    user::User,
};

const MAX_NAME: usize = 100;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/servers", get(list).post(add))
        .route("/servers/test", post(test))
        .route("/servers/{id}", put(change).delete(remove))
        .route("/servers/{id}/account", put(connect).delete(disconnect))
}

#[derive(Serialize)]
struct Listed {
    #[serde(flatten)]
    server: Server,
    /// The user's own.
    account: Option<Account>,
}

async fn list(
    User(user): User,
    State(state): State<AppState>,
) -> Result<Json<Vec<Listed>>, Refusal> {
    let mut accounts = state.store.accounts(user).await?;
    let listed = |server: Server| {
        let at = accounts.iter().position(|it| it.server_id == server.id);
        let account = at.map(|at| accounts.swap_remove(at));
        Listed { server, account }
    };
    Ok(Json(
        state
            .store
            .servers()
            .await?
            .into_iter()
            .map(listed)
            .collect(),
    ))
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

#[derive(Deserialize)]
struct Connecting {
    /// The one the user saw. The token goes there or nowhere.
    address: String,
    token: Token,
}

async fn connect(
    User(user): User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Body(Connecting { address, token }): Body<Connecting>,
) -> Result<StatusCode, Refusal> {
    let moved = || {
        Refusal::new(
            StatusCode::CONFLICT,
            "The server’s address was just changed. See whether you trust the new one with your token.",
        )
    };
    let server = state
        .store
        .server(id)
        .await?
        .ok_or_else(Refusal::no_server)?;
    if server.address != address {
        return Err(moved());
    }
    if token.header().is_none() {
        let error = "This isn’t a token. Paste the whole of it, and nothing else.";
        return Err(Refusal::new(StatusCode::BAD_REQUEST, error));
    }
    let account = ask(&state, &server, &token).await.map_err(|failure| {
        // It's the token that's wrong here, not the user's right to connect.
        let status = match failure {
            Failure::Token(_) => StatusCode::BAD_REQUEST,
            _ => failure.status(),
        };
        Refusal::new(status, failure.says(&address))
    })?;
    let store = &state.store;
    if store.connect(user, &address, &token, &account).await? {
        return Ok(StatusCode::NO_CONTENT);
    }
    // It was changed or removed while the token was checked.
    Err(match store.server(id).await? {
        Some(_) => moved(),
        None => Refusal::no_server(),
    })
}

/// Whose token it is. One that can't comment is refused.
async fn ask(state: &AppState, server: &Server, token: &Token) -> Result<Account, Failure> {
    let session = state.gitlab.session(&server.address, Some(token.clone()))?;
    let user = session.user().await?;
    let about = session.about_token().await?;
    if about
        .as_ref()
        .is_some_and(|it| !it.scopes.iter().any(|scope| scope == "api"))
    {
        return Err(Failure::Token(Refused::Scope));
    }
    Ok(Account {
        server_id: server.id,
        username: user.username,
        name: user.name,
        expires_at: about.and_then(|about| about.expires_at),
    })
}

async fn disconnect(
    User(user): User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, Refusal> {
    state.store.disconnect(id, user).await?;
    Ok(StatusCode::NO_CONTENT)
}
