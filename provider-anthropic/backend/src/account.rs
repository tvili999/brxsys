//! The Anthropic API key the provider answers with, pasted on the settings page. A key is checked
//! with the API before it's kept (listing the models, which spends no tokens), so a kept key is
//! one that worked. It's stored in the data dir, readable by the provider only, and never sent
//! back.

use std::{
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
    sync::{Arc, RwLock},
};

use axum::{
    Json, Router,
    extract::{FromRequestParts, State},
    http::{StatusCode, request::Parts},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::{Deserialize, Serialize};

use crate::{AppState, anthropic::Api};

const MAX_KEY_LEN: usize = 4096;

pub struct Account {
    path: PathBuf,
    api: Arc<Api>,
    key: RwLock<Option<String>>,
    /// One change at a time.
    changing: tokio::sync::Mutex<()>,
}

impl Account {
    pub fn load(path: PathBuf, api: Arc<Api>) -> Arc<Self> {
        let key = std::fs::read_to_string(&path)
            .ok()
            .map(|key| key.trim().to_owned())
            .filter(|key| !key.is_empty());
        Arc::new(Self {
            path,
            api,
            key: RwLock::new(key),
            changing: tokio::sync::Mutex::new(()),
        })
    }

    pub fn has_key(&self) -> bool {
        self.key.read().unwrap().is_some()
    }

    /// The key to answer with, once there is one.
    pub fn key(&self) -> Option<String> {
        self.key.read().unwrap().clone()
    }

    fn save(&self, key: Option<&str>) -> std::io::Result<()> {
        match key {
            Some(key) => {
                let mut file = std::fs::OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .mode(0o600)
                    .open(&self.path)?;
                file.write_all(key.as_bytes())?;
            }
            None => match std::fs::remove_file(&self.path) {
                Err(err) if err.kind() != std::io::ErrorKind::NotFound => return Err(err),
                _ => {}
            },
        }
        *self.key.write().unwrap() = key.map(str::to_owned);
        Ok(())
    }
}

pub fn router() -> Router<AppState> {
    Router::new().route("/account", get(show).put(set_key).delete(remove_key))
}

#[derive(Serialize)]
struct AccountView {
    has_key: bool,
}

async fn show(_user: User, State(state): State<AppState>) -> Json<AccountView> {
    Json(AccountView {
        has_key: state.account.has_key(),
    })
}

#[derive(Deserialize)]
struct SetKey {
    key: String,
}

/// Keeps the key if the API takes it; a key it doesn't is refused and the current one stays.
async fn set_key(
    _user: User,
    State(state): State<AppState>,
    Json(body): Json<SetKey>,
) -> Result<StatusCode, Refused> {
    let key = body.key.trim();
    if key.is_empty() || key.len() > MAX_KEY_LEN || key.chars().any(|c| !c.is_ascii_graphic()) {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "that doesn't look like an Anthropic API key",
        ));
    }
    let account = &state.account;
    let _changing = account.changing.lock().await;
    if let Err(reason) = account.api.check(key).await {
        tracing::info!(%reason, "a key was refused");
        return Err(error(
            StatusCode::BAD_REQUEST,
            &format!("The key didn't work: {reason}"),
        ));
    }
    account.save(Some(key)).map_err(internal)?;
    tracing::info!("API key set");
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_key(_user: User, State(state): State<AppState>) -> Result<StatusCode, Refused> {
    let _changing = state.account.changing.lock().await;
    state.account.save(None).map_err(internal)?;
    tracing::info!("API key removed");
    Ok(StatusCode::NO_CONTENT)
}

/// The key is managed by people: a call must carry a user, as the system's proxy names them in
/// `X-Brxsys-User`. A package's call made for a user (marked `X-Brxsys-For-User`) isn't the user
/// in person, so it can't set or remove the key.
struct User;

/// Set by the system on a package's call made for a user.
const MADE_FOR_USER: &str = "x-brxsys-for-user";

impl<S: Send + Sync> FromRequestParts<S> for User {
    type Rejection = Refused;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Refused> {
        if parts.headers.contains_key(MADE_FOR_USER) {
            Err(error(
                StatusCode::FORBIDDEN,
                "a package's call made for a user can't act as the user here",
            ))
        } else if parts.headers.contains_key("x-brxsys-user") {
            Ok(Self)
        } else {
            Err(error(
                StatusCode::UNAUTHORIZED,
                "a signed-in user is required",
            ))
        }
    }
}

/// A refused call, answered with `{ "error": "..." }`.
struct Refused(StatusCode, String);

impl IntoResponse for Refused {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({ "error": self.1 }))).into_response()
    }
}

fn error(status: StatusCode, message: &str) -> Refused {
    Refused(status, message.to_owned())
}

fn internal(err: std::io::Error) -> Refused {
    tracing::error!(%err, "couldn't save the key");
    error(StatusCode::INTERNAL_SERVER_ERROR, "internal error")
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use serde_json::{Value, json};
    use tower::ServiceExt;

    use super::*;
    use crate::tests::{FakeApi, state};

    async fn user(headers: &[(&str, &str)]) -> StatusCode {
        let mut request = Request::get("/");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let mut parts = request.body(()).unwrap().into_parts().0;
        match User::from_request_parts(&mut parts, &()).await {
            Ok(User) => StatusCode::OK,
            Err(Refused(status, _)) => status,
        }
    }

    #[tokio::test]
    async fn only_the_user_in_person_manages_the_key() {
        assert_eq!(user(&[("x-brxsys-user", "1")]).await, StatusCode::OK);
        assert_eq!(
            user(&[("x-brxsys-source-pkg", "agent")]).await,
            StatusCode::UNAUTHORIZED
        );
        let for_user = [
            ("x-brxsys-user", "1"),
            ("x-brxsys-source-pkg", "environment-incus"),
            ("x-brxsys-for-user", "1"),
        ];
        assert_eq!(user(&for_user).await, StatusCode::FORBIDDEN);
    }

    async fn call(state: &AppState, method: &str, body: Option<Value>) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri("/account")
            .header("x-brxsys-user", "1")
            .header("content-type", "application/json");
        let body = body.map_or_else(Body::empty, |body| Body::from(body.to_string()));
        let response = router()
            .with_state(state.clone())
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap_or_default())
    }

    #[tokio::test]
    async fn keeps_a_key_that_works_and_never_shows_it() {
        let fake = FakeApi::start().await;
        let (state, dir) = state(&fake.url);
        let path = dir.join("anthropic-key");

        assert_eq!(call(&state, "GET", None).await.1, json!({"has_key": false}));
        let (status, body) = call(&state, "PUT", Some(json!({"key": "sk-ant-wrong"}))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let error = body["error"].as_str().unwrap();
        assert!(error.contains("invalid x-api-key"), "{error}");
        assert!(!state.account.has_key() && !path.exists());

        let (status, _) = call(&state, "PUT", Some(json!({"key": " sk-ant-good \n"}))).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert_eq!(state.account.key().as_deref(), Some("sk-ant-good"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "sk-ant-good");
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let (status, body) = call(&state, "GET", None).await;
        assert_eq!((status, body), (StatusCode::OK, json!({"has_key": true})));
        // The check listed the models with the key and the API version, and nothing else.
        let seen = fake.requests();
        assert_eq!(seen.last().unwrap().path, "/v1/models?limit=1");
        assert_eq!(seen.last().unwrap().key, "sk-ant-good");
        assert_eq!(seen.last().unwrap().version, crate::anthropic::VERSION);

        // A key that doesn't work leaves the one that does.
        let (status, _) = call(&state, "PUT", Some(json!({"key": "sk-ant-wrong"}))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(state.account.key().as_deref(), Some("sk-ant-good"));
        let (status, _) = call(&state, "PUT", Some(json!({"key": "two words"}))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(fake.requests().len(), seen.len() + 1);

        let (status, _) = call(&state, "DELETE", None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert!(!state.account.has_key() && !path.exists());
        assert_eq!(call(&state, "DELETE", None).await.0, StatusCode::NO_CONTENT);

        // Loaded again from the data dir on a restart.
        call(&state, "PUT", Some(json!({"key": "sk-ant-good"}))).await;
        let again = Account::load(path, Arc::clone(&state.api));
        assert_eq!(again.key().as_deref(), Some("sk-ant-good"));
    }
}
