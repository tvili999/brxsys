//! Which Ollama server the provider answers with: its address and the context length to ask it
//! for, set on the settings page and kept in the data dir. A new address is checked before it's
//! kept.

use std::{
    net::Ipv6Addr,
    path::PathBuf,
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
use reqwest::Url;
use serde::{Deserialize, Serialize};

use crate::{AppState, models};

/// Ollama's, when an address names none.
const DEFAULT_PORT: u16 = 11434;
const MAX_ADDRESS_LEN: usize = 500;
/// How long checking an address may take.
const CHECK_TIMEOUT: Duration = Duration::from_secs(10);
/// The context lengths that make sense to ask for.
const CONTEXT_LENGTHS: std::ops::RangeInclusive<u64> = 1024..=10_000_000;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Settings {
    /// The server's base URL, without a slash at the end.
    pub address: String,
    /// Tokens (`num_ctx`), for every model up to what it was made for; the server decides when
    /// unset.
    #[serde(default)]
    pub context_length: Option<u64>,
}

pub struct Server {
    path: PathBuf,
    settings: RwLock<Option<Settings>>,
    /// One change at a time.
    changing: tokio::sync::Mutex<()>,
}

impl Server {
    pub fn load(path: PathBuf) -> Arc<Self> {
        let settings = std::fs::read(&path).ok().and_then(|json| {
            serde_json::from_slice(&json)
                .inspect_err(|err| tracing::error!(%err, "couldn't read the settings"))
                .ok()
        });
        Arc::new(Self {
            path,
            settings: RwLock::new(settings),
            changing: tokio::sync::Mutex::new(()),
        })
    }

    /// The server to answer with, once there is one.
    pub fn settings(&self) -> Option<Settings> {
        self.settings.read().unwrap().clone()
    }

    fn save(&self, settings: Option<Settings>) -> std::io::Result<()> {
        match &settings {
            Some(settings) => {
                // Through a new file, so a full disk can't leave half of one.
                let new = self.path.with_extension("new");
                std::fs::write(&new, serde_json::to_vec(settings)?)?;
                std::fs::rename(&new, &self.path)?;
            }
            None => match std::fs::remove_file(&self.path) {
                Err(err) if err.kind() != std::io::ErrorKind::NotFound => return Err(err),
                _ => {}
            },
        }
        *self.settings.write().unwrap() = settings;
        Ok(())
    }
}

/// The base URL an address as people write it means: an IP or a host name, maybe with a port, or
/// a URL. Without a port it's Ollama's, or HTTPS's own.
pub fn normalize(address: &str) -> Result<String, String> {
    let invalid = || {
        "that doesn't look like an address: use an IP or a host name, like 10.0.0.5 or \
         10.0.0.5:11434, or a URL"
            .to_owned()
    };
    let address = address.trim();
    if address.is_empty()
        || address.len() > MAX_ADDRESS_LEN
        || address.contains(char::is_whitespace)
    {
        return Err(invalid());
    }
    let (scheme, rest) = match address.split_once("://") {
        Some((scheme, rest)) => (scheme.to_ascii_lowercase(), rest),
        None => ("http".to_owned(), address),
    };
    if scheme != "http" && scheme != "https" {
        return Err("only http and https addresses work".into());
    }
    let rest = if rest.parse::<Ipv6Addr>().is_ok() {
        format!("[{rest}]")
    } else {
        rest.to_owned()
    };
    let mut url = Url::parse(&format!("{scheme}://{rest}")).map_err(|_| invalid())?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("the address can't have a user name, a query or a fragment".into());
    }
    // The URL forgets a port that's its scheme's default, so `:80` is looked for in the text.
    let named_port = rest
        .split('/')
        .next()
        .and_then(|authority| authority.rsplit_once(':'))
        .is_some_and(|(_, port)| !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()));
    if scheme == "http" && !named_port {
        url.set_port(Some(DEFAULT_PORT)).map_err(|()| invalid())?;
    }
    let base = url.as_str().trim_end_matches('/');
    // The API's own path, copied along with the address.
    let base = base
        .strip_suffix("/api")
        .or_else(|| base.strip_suffix("/v1"))
        .unwrap_or(base);
    Ok(base.trim_end_matches('/').to_owned())
}

/// What may be wrong with an address that couldn't be reached.
fn advice(address: &str) -> &'static str {
    let host = Url::parse(address)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_default();
    if host == "localhost" || host.starts_with("127.") || host == "[::1]" {
        "This address is the provider's own container: use the IP of the machine Ollama runs on."
    } else {
        "Ollama listens only on its own machine by default: start it with OLLAMA_HOST=0.0.0.0, \
         and let its port through the firewall."
    }
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/server", get(show).put(set).delete(remove))
        .route("/models", get(models))
}

#[derive(Serialize)]
struct ServerView {
    /// Null when none is set.
    server: Option<Settings>,
}

async fn show(_user: User, State(state): State<AppState>) -> Json<ServerView> {
    Json(ServerView {
        server: state.server.settings(),
    })
}

async fn set(
    _user: User,
    State(state): State<AppState>,
    Json(body): Json<Settings>,
) -> Result<Json<ServerView>, Refused> {
    let bad = |message: &str| error(StatusCode::BAD_REQUEST, message);
    let address = normalize(&body.address).map_err(|message| bad(&message))?;
    if let Some(length) = body.context_length
        && !CONTEXT_LENGTHS.contains(&length)
    {
        return Err(bad("the context length must be at least 1024 tokens"));
    }
    let _changing = state.server.changing.lock().await;
    // The address kept already isn't checked again: the context length can be changed while the
    // server is off.
    if state.server.settings().is_none_or(|s| s.address != address)
        && let Err(failure) = state.api.tags(&address, CHECK_TIMEOUT).await
    {
        tracing::info!(address, reason = failure.message, "an address was refused");
        let mut message = format!("{address}: {}.", failure.message);
        if failure.status.is_none() {
            message = format!("{message} {}", advice(&address));
        }
        return Err(bad(&message));
    }
    let settings = Settings {
        address,
        context_length: body.context_length,
    };
    tracing::info!(?settings, "server set");
    state.server.save(Some(settings)).map_err(internal)?;
    Ok(Json(ServerView {
        server: state.server.settings(),
    }))
}

async fn remove(_user: User, State(state): State<AppState>) -> Result<StatusCode, Refused> {
    let _changing = state.server.changing.lock().await;
    state.server.save(None).map_err(internal)?;
    tracing::info!("server removed");
    Ok(StatusCode::NO_CONTENT)
}

/// The models the agent can use, or why the server doesn't say.
async fn models(
    _user: User,
    State(state): State<AppState>,
) -> Result<Json<Vec<models::ModelView>>, Refused> {
    let Some(settings) = state.server.settings() else {
        return Ok(Json(Vec::new()));
    };
    match models::available(&state.api, &settings, CHECK_TIMEOUT).await {
        Ok(models) => Ok(Json(models.iter().map(models::view).collect())),
        Err(failure) => Err(error(StatusCode::BAD_GATEWAY, &failure.message)),
    }
}

/// The server is managed by people: a call must carry a user, as the system's proxy names them in
/// `X-Brxsys-User`. A package's call made for a user (marked `X-Brxsys-For-User`) isn't the user
/// in person, so it can't change it.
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
    tracing::error!(%err, "couldn't save the settings");
    error(StatusCode::INTERNAL_SERVER_ERROR, "internal error")
}

#[cfg(test)]
mod tests {
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use serde_json::{Value, json};
    use tower::ServiceExt;

    use super::*;
    use crate::tests::{FakeOllama, state};

    #[test]
    fn reads_addresses_as_people_write_them() {
        for (written, meant) in [
            ("10.0.0.5", "http://10.0.0.5:11434"),
            (" 10.0.0.5:8000/ ", "http://10.0.0.5:8000"),
            ("http://10.0.0.5", "http://10.0.0.5:11434"),
            ("http://10.0.0.5:80", "http://10.0.0.5"),
            ("http://10.0.0.5:11434/api", "http://10.0.0.5:11434"),
            ("http://gpu:11434/v1/", "http://gpu:11434"),
            ("gpu.lan", "http://gpu.lan:11434"),
            ("https://ollama.example.com", "https://ollama.example.com"),
            ("https://example.com/ollama/", "https://example.com/ollama"),
            ("fd00::5", "http://[fd00::5]:11434"),
            ("[fd00::5]:99", "http://[fd00::5]:99"),
        ] {
            assert_eq!(normalize(written).as_deref(), Ok(meant), "{written}");
        }
        for wrong in [
            "",
            "999.0.0.5",
            "two words",
            "ftp://gpu",
            "http://me:pw@gpu",
            "gpu?x=1",
            "gpu:99999",
        ] {
            assert!(normalize(wrong).is_err(), "{wrong}");
        }
    }

    async fn call(
        state: &AppState,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("content-type", "application/json");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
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

    const USER: &[(&str, &str)] = &[("x-brxsys-user", "1")];

    #[tokio::test]
    async fn only_the_user_in_person_manages_the_server() {
        let (state, _dir) = state();
        for (headers, status) in [
            (USER, StatusCode::OK),
            (
                &[("x-brxsys-source-pkg", "agent")][..],
                StatusCode::UNAUTHORIZED,
            ),
            (
                &[("x-brxsys-user", "1"), ("x-brxsys-for-user", "1")][..],
                StatusCode::FORBIDDEN,
            ),
        ] {
            assert_eq!(
                call(&state, "GET", "/server", headers, None).await.0,
                status
            );
        }
    }

    #[tokio::test]
    async fn keeps_a_server_that_answers() {
        let fake = FakeOllama::start().await;
        let (state, dir) = state();
        let put = async |body: Value| call(&state, "PUT", "/server", USER, Some(body)).await;

        // Nothing listens there.
        let (status, body) = put(json!({"address": "127.0.0.1:9"})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let message = body["error"].as_str().unwrap();
        assert!(message.contains("own container"), "{message}");
        assert_eq!(state.server.settings(), None);

        let address = fake.url.strip_prefix("http://").unwrap();
        let (status, body) = put(json!({"address": address, "context_length": 32768})).await;
        assert_eq!(status, StatusCode::OK);
        let kept = json!({"server": {"address": fake.url, "context_length": 32768}});
        assert_eq!(body, kept);
        let (_, body) = call(&state, "GET", "/server", USER, None).await;
        assert_eq!(body, kept);
        let (status, body) = call(&state, "GET", "/models", USER, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body[0]["name"], "gpt-oss:20b");

        // One that doesn't answer leaves the one that does.
        let (status, _) = put(json!({"address": "127.0.0.1:9"})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let (status, _) = put(json!({"address": address, "context_length": 5})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(state.server.settings().unwrap().context_length, Some(32768));

        // Loaded again from the data dir on a restart.
        let again = Server::load(dir.join("server.json"));
        assert_eq!(again.settings(), state.server.settings());

        let (status, _) = call(&state, "DELETE", "/server", USER, None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert_eq!(state.server.settings(), None);
        assert!(!dir.join("server.json").exists());
    }

    #[tokio::test]
    async fn changes_the_context_length_while_the_server_is_off() {
        let (state, _dir) = state();
        let off = Settings {
            address: "http://127.0.0.1:9".into(),
            context_length: None,
        };
        state.server.save(Some(off)).unwrap();
        let body = json!({"address": "127.0.0.1:9", "context_length": 8192});
        let (status, _) = call(&state, "PUT", "/server", USER, Some(body)).await;
        assert_eq!(status, StatusCode::OK);
        let (status, body) = call(&state, "GET", "/models", USER, None).await;
        assert_eq!(status, StatusCode::BAD_GATEWAY);
        assert!(body["error"].as_str().unwrap().contains("couldn't reach"));
    }
}
