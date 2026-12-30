//! The agent package, which runs the automations' steps as sessions of the user's (see its
//! `automations.rs`). It's called through the system's proxy with the kanban's token; AGENT_PACKAGE
//! names it (`agent` unless set, e.g. `dev_agent` in dev). In dev, AGENT_SYSTEM_URL and
//! AGENT_SYSTEM_TOKEN call it on another system than the one in BRXSYS_URL.

use std::{env, time::Duration};

use serde::Deserialize;
use serde_json::{Value, json};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Starting a session asks the providers for their models first, which may take a while.
const CALL_TIMEOUT: Duration = Duration::from_secs(30);

/// Where the sessions go in the user's tree in the agent.
pub const FOLDER: &str = ".automations";

#[derive(Clone)]
pub struct Agent {
    /// The package's name, and its address with the token to call it, if the system is known.
    pub package: String,
    target: Option<(String, Option<String>)>,
    http: reqwest::Client,
}

/// A session the agent started.
#[derive(Deserialize, Debug)]
pub struct Started {
    pub id: i64,
}

/// Where a session is.
#[derive(Deserialize, Debug, PartialEq)]
pub struct Status {
    /// A reply is on the way.
    pub running: bool,
    /// Its run waits for the user to approve a call.
    #[serde(default)]
    pub waiting: bool,
    /// How its last run ended: `round_limit`, `error`, `end_turn` or `stopped`; none while it
    /// runs or never ran, and from an agent too old to say.
    #[serde(default)]
    pub last_end: Option<String>,
    /// The error's text, for `error`.
    #[serde(default)]
    pub last_error: Option<String>,
}

impl Agent {
    pub fn from_env() -> Self {
        let var = |name| {
            env::var(name)
                .ok()
                .filter(|value: &String| !value.is_empty())
        };
        let package = var("AGENT_PACKAGE").unwrap_or_else(|| "agent".into());
        // In dev, AGENT_SYSTEM_URL and AGENT_SYSTEM_TOKEN can name another system whose agent
        // runs the steps, e.g. the remote one the kanban is tunnelled into.
        let system = var("AGENT_SYSTEM_URL").zip(var("AGENT_SYSTEM_TOKEN"));
        let target = system
            .or_else(|| var("BRXSYS_URL").zip(var("BRXSYS_TOKEN")))
            .map(|(url, token)| {
                let url = format!("{}/pkg/{package}", url.trim_end_matches('/'));
                (url, Some(token))
            });
        if target.is_none() {
            tracing::warn!("BRXSYS_URL or BRXSYS_TOKEN isn't set; automations can't start agents");
        }
        Self::new(package, target)
    }

    /// An agent answering at `url` itself, as in tests.
    #[cfg(test)]
    pub fn at(url: &str) -> Self {
        Self::new(
            "agent".into(),
            Some((url.trim_end_matches('/').into(), None)),
        )
    }

    fn new(package: String, target: Option<(String, Option<String>)>) -> Self {
        // reqwest's TLS needs a crypto provider (see main.rs); tests build one without main.
        let _ = rustls::crypto::ring::default_provider().install_default();
        Self {
            package,
            target,
            http: reqwest::Client::builder()
                .connect_timeout(CONNECT_TIMEOUT)
                .timeout(CALL_TIMEOUT)
                .build()
                .expect("failed to build the HTTP client"),
        }
    }

    fn request(
        &self,
        method: reqwest::Method,
        path: &str,
    ) -> Result<reqwest::RequestBuilder, String> {
        let (url, token) = self
            .target
            .as_ref()
            .ok_or("the kanban doesn't know where the system is")?;
        let request = self
            .http
            .request(method, format!("{url}/api/automations{path}"));
        Ok(match token {
            Some(token) => request.bearer_auth(token),
            None => request,
        })
    }

    /// Sends a request; `None` for a 404.
    async fn send(
        &self,
        request: reqwest::RequestBuilder,
    ) -> Result<Option<reqwest::Response>, String> {
        let response = request
            .send()
            .await
            .map_err(|err| format!("couldn't reach {}: {err}", self.package))?;
        let status = response.status();
        if status == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !status.is_success() {
            let body: Value = response.json().await.unwrap_or_default();
            return Err(body["error"].as_str().map_or_else(
                || format!("{} answered {status}", self.package),
                str::to_owned,
            ));
        }
        Ok(Some(response))
    }

    /// Starts a saved session for the user in their [`FOLDER`], with its first message.
    pub async fn start(
        &self,
        user: i64,
        title: &str,
        text: &str,
        model: &str,
        approvals: &str,
    ) -> Result<Started, String> {
        let request = self
            .request(reqwest::Method::POST, "/sessions")?
            .json(&json!({
                "user": user,
                "title": title,
                "text": text,
                "model": model,
                "approvals": approvals,
                "folder": FOLDER,
                // Kept until the kanban deletes it (see `automations::remove_sessions`): the
                // agent's own cleanup takes only the sessions nobody saved.
                "saved": true,
            }));
        let response = self
            .send(request)
            .await?
            .ok_or_else(|| format!("{} has no automations", self.package))?;
        response.json().await.map_err(|err| err.to_string())
    }

    /// Where the session is; `None` once it's gone.
    pub async fn status(&self, user: i64, session: i64) -> Result<Option<Status>, String> {
        let request = self.request(
            reqwest::Method::GET,
            &format!("/sessions/{session}?user={user}"),
        )?;
        match self.send(request).await? {
            Some(response) => response
                .json()
                .await
                .map(Some)
                .map_err(|err| err.to_string()),
            None => Ok(None),
        }
    }

    /// Sends the session a message as the user, which starts a reply. Fails while a reply is on
    /// the way, and for a session that's gone.
    pub async fn message(&self, user: i64, session: i64, text: &str) -> Result<(), String> {
        let request = self
            .request(
                reqwest::Method::POST,
                &format!("/sessions/{session}/messages"),
            )?
            .json(&json!({ "user": user, "text": text }));
        self.send(request)
            .await?
            .map(|_| ())
            .ok_or_else(|| format!("session {session} is gone"))
    }

    /// Stops the session's reply and its subagents, keeping the session.
    pub async fn stop(&self, user: i64, session: i64) -> Result<(), String> {
        let request = self.request(
            reqwest::Method::POST,
            &format!("/sessions/{session}/stop?user={user}"),
        )?;
        self.send(request).await.map(|_| ())
    }

    /// Stops the session's subagents, which would go on after its reply, and answers once they've
    /// ended. The reply goes on, but can't start more.
    pub async fn stop_subagents(&self, user: i64, session: i64) -> Result<(), String> {
        let request = self.request(
            reqwest::Method::POST,
            &format!("/sessions/{session}/subagents/stop?user={user}"),
        )?;
        self.send(request).await.map(|_| ())
    }

    /// Deletes the session; one that's gone already is fine.
    pub async fn delete(&self, user: i64, session: i64) -> Result<(), String> {
        let request = self.request(
            reqwest::Method::DELETE,
            &format!("/sessions/{session}?user={user}"),
        )?;
        self.send(request).await.map(|_| ())
    }
}
