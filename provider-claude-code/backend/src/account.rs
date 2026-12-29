//! The Claude account the provider answers with: a long-lived token from `claude setup-token`,
//! pasted on the settings page. A token is tried with a tiny request before it's kept, so a kept
//! token is one that worked. It's stored in the data dir, readable by the provider only, and never
//! sent back.

use std::{
    env,
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
    process::Stdio,
    sync::{Arc, RwLock},
    time::Duration,
};

use axum::{
    Json, Router,
    extract::{FromRequestParts, State},
    http::{StatusCode, request::Parts},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::{Deserialize, Serialize};
use tokio::{io::AsyncWriteExt, process::Command};

use crate::AppState;

const MAX_TOKEN_LEN: usize = 4096;
/// The check's model and prompt: the smallest model, a one-word answer.
const CHECK_MODEL: &str = "claude-haiku-5-5";
const CHECK_PROMPT: &str = "Reply with OK.";
const CHECK_TIMEOUT: Duration = Duration::from_secs(90);

pub struct Account {
    path: PathBuf,
    /// The `claude` binary; CLAUDE_BIN overrides it, e.g. with a stand-in for testing.
    claude: PathBuf,
    token: RwLock<Option<String>>,
    /// One sign-in at a time.
    changing: tokio::sync::Mutex<()>,
}

impl Account {
    pub fn load(path: PathBuf, claude: PathBuf) -> Arc<Self> {
        let token = std::fs::read_to_string(&path)
            .ok()
            .map(|token| token.trim().to_owned())
            .filter(|token| !token.is_empty());
        Arc::new(Self {
            path,
            claude,
            token: RwLock::new(token),
            changing: tokio::sync::Mutex::new(()),
        })
    }

    pub fn signed_in(&self) -> bool {
        self.token.read().unwrap().is_some()
    }

    /// The token to answer with, once signed in.
    pub fn token(&self) -> Option<String> {
        self.token.read().unwrap().clone()
    }

    /// The `claude` binary.
    pub fn claude(&self) -> &std::path::Path {
        &self.claude
    }

    /// Asks Claude Code one tiny question with the token. Err is why it didn't work.
    async fn check(&self, token: &str) -> Result<(), String> {
        let mut child = Command::new(&self.claude)
            .args(["-p", "--output-format", "json", "--model", CHECK_MODEL])
            // No tools, MCP servers, skills, settings or saved session: only the answer.
            .args([
                "--tools",
                "",
                "--strict-mcp-config",
                "--disable-slash-commands",
            ])
            .args(["--setting-sources", "", "--no-session-persistence"])
            .current_dir(env::temp_dir())
            .env("CLAUDE_CODE_OAUTH_TOKEN", token)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|err| format!("couldn't start Claude Code: {err}"))?;
        let mut stdin = child.stdin.take().expect("piped");
        stdin
            .write_all(CHECK_PROMPT.as_bytes())
            .await
            .map_err(|err| format!("couldn't talk to Claude Code: {err}"))?;
        drop(stdin);

        let output = tokio::time::timeout(CHECK_TIMEOUT, child.wait_with_output())
            .await
            .map_err(|_| "Claude Code didn't answer in time".to_owned())?
            .map_err(|err| format!("Claude Code failed: {err}"))?;
        check_result(&output.stdout, &output.stderr)
    }

    fn save(&self, token: Option<&str>) -> std::io::Result<()> {
        match token {
            Some(token) => {
                let mut file = std::fs::OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .mode(0o600)
                    .open(&self.path)?;
                file.write_all(token.as_bytes())?;
            }
            None => match std::fs::remove_file(&self.path) {
                Err(err) if err.kind() != std::io::ErrorKind::NotFound => return Err(err),
                _ => {}
            },
        }
        *self.token.write().unwrap() = token.map(str::to_owned);
        Ok(())
    }
}

/// What `claude -p --output-format json` printed: a result, which may be an error (e.g. "401
/// OAuth access token is invalid"). Without one, stderr says what went wrong.
fn check_result(stdout: &[u8], stderr: &[u8]) -> Result<(), String> {
    #[derive(Deserialize)]
    struct Answer {
        #[serde(default)]
        is_error: bool,
        #[serde(default)]
        result: String,
    }
    match serde_json::from_slice::<Answer>(stdout) {
        Ok(answer) if !answer.is_error => Ok(()),
        Ok(answer) if !answer.result.is_empty() => Err(answer.result),
        _ => {
            let stderr = String::from_utf8_lossy(stderr);
            let stderr = stderr.trim();
            Err(match stderr.lines().last() {
                Some(line) => format!("Claude Code failed: {line}"),
                None => "Claude Code failed without saying why".into(),
            })
        }
    }
}

pub fn router() -> Router<AppState> {
    Router::new().route("/account", get(show).put(sign_in).delete(sign_out))
}

#[derive(Serialize)]
struct AccountView {
    signed_in: bool,
}

async fn show(_user: User, State(state): State<AppState>) -> Json<AccountView> {
    Json(AccountView {
        signed_in: state.account.signed_in(),
    })
}

#[derive(Deserialize)]
struct SignIn {
    token: String,
}

/// Keeps the token if it works; a token that doesn't is refused and the current one stays.
async fn sign_in(
    _user: User,
    State(state): State<AppState>,
    Json(body): Json<SignIn>,
) -> Result<StatusCode, Response> {
    let token = body.token.trim();
    if token.is_empty() || token.len() > MAX_TOKEN_LEN || token.chars().any(char::is_whitespace) {
        return Err(error(
            StatusCode::BAD_REQUEST,
            "that doesn't look like a token from claude setup-token",
        ));
    }
    let account = &state.account;
    let _changing = account.changing.lock().await;
    if let Err(reason) = account.check(token).await {
        tracing::info!(%reason, "a token was refused");
        return Err(error(
            StatusCode::BAD_REQUEST,
            &format!("The token didn't work: {reason}"),
        ));
    }
    account.save(Some(token)).map_err(internal)?;
    tracing::info!("signed in");
    Ok(StatusCode::NO_CONTENT)
}

async fn sign_out(_user: User, State(state): State<AppState>) -> Result<StatusCode, Response> {
    let _changing = state.account.changing.lock().await;
    state.account.save(None).map_err(internal)?;
    tracing::info!("signed out");
    Ok(StatusCode::NO_CONTENT)
}

/// The account is managed by people: a call must carry a user, as the system's proxy names them
/// in `X-Brxsys-User`. A package's call made for a user (marked `X-Brxsys-For-User`) isn't the
/// user in person, so it can't sign the account in or out.
struct User;

/// Set by the system on a package's call made for a user.
const MADE_FOR_USER: &str = "x-brxsys-for-user";

impl<S: Send + Sync> FromRequestParts<S> for User {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Response> {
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

fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(serde_json::json!({ "error": message }))).into_response()
}

fn internal(err: std::io::Error) -> Response {
    tracing::error!(%err, "couldn't save the token");
    error(StatusCode::INTERNAL_SERVER_ERROR, "internal error")
}

#[cfg(test)]
mod tests {
    use axum::http::Request;

    use super::*;

    async fn user(headers: &[(&str, &str)]) -> StatusCode {
        let mut request = Request::get("/");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let mut parts = request.body(()).unwrap().into_parts().0;
        match User::from_request_parts(&mut parts, &()).await {
            Ok(User) => StatusCode::OK,
            Err(response) => response.status(),
        }
    }

    #[tokio::test]
    async fn only_the_user_in_person_manages_the_account() {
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

    #[test]
    fn reads_the_check_result() {
        assert_eq!(
            check_result(br#"{"is_error":false,"result":"OK"}"#, b""),
            Ok(())
        );
        assert_eq!(
            check_result(
                br#"{"is_error":true,"result":"Failed to authenticate. API Error: 401 OAuth access token is invalid."}"#,
                b""
            ),
            Err("Failed to authenticate. API Error: 401 OAuth access token is invalid.".into())
        );
        assert_eq!(
            check_result(b"", b"warning\nerror: no such model\n"),
            Err("Claude Code failed: error: no such model".into())
        );
    }
}
