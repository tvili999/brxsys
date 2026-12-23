//! The agent package, whose sessions the watch page shows (see its `automations.rs`). It's called
//! through the system's proxy with this package's token, naming the user; AGENT_PACKAGE names it
//! (`agent` unless set, e.g. `dev_agent` in dev).

use serde::Deserialize;
use serde_json::{Value, json};

use crate::system::{self, System};

/// The folder at the top of the user's tree in the agent that the sessions go in.
pub const FOLDER: &str = "Computer use";

#[derive(Clone)]
pub struct Agent {
    pub package: String,
    system: System,
}

#[derive(Deserialize)]
struct Started {
    id: i64,
}

/// Where a session is.
#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    /// A reply is on the way.
    pub running: bool,
    /// Its run waits for the user to approve a call.
    #[serde(default)]
    pub waiting: bool,
}

impl Agent {
    pub fn new(package: String, system: System) -> Self {
        Self { package, system }
    }

    pub fn from_env(system: System) -> Self {
        let package = system::non_empty("AGENT_PACKAGE").unwrap_or_else(|| "agent".into());
        Self::new(package, system)
    }

    fn request(
        &self,
        method: reqwest::Method,
        path: &str,
    ) -> Result<reqwest::RequestBuilder, String> {
        self.system.request(
            method,
            &format!("/pkg/{}/api/automations{path}", self.package),
        )
    }

    /// The agent's error in its answer, or what went wrong.
    async fn failed(&self, response: reqwest::Response) -> String {
        let status = response.status();
        let body: Value = response.json().await.unwrap_or_default();
        body["error"].as_str().map_or_else(
            || format!("{} answered {status}", self.package),
            str::to_owned,
        )
    }

    /// Starts a saved session for the user in [`FOLDER`], with `note` as its first message: a note
    /// that starts no run, which the model sees when the user writes. Its id.
    pub async fn start(&self, user: i64, title: &str, note: &str) -> Result<i64, String> {
        let response = self
            .request(reqwest::Method::POST, "/sessions")?
            .json(&json!({
                "user": user,
                "title": title,
                "text": note,
                "reply": false,
                "folder": FOLDER,
                "saved": true,
            }))
            .send()
            .await
            .map_err(|err| format!("couldn't reach {}: {err}", self.package))?;
        if !response.status().is_success() {
            return Err(self.failed(response).await);
        }
        let started: Started = response
            .json()
            .await
            .map_err(|err| format!("couldn't read {}'s answer: {err}", self.package))?;
        Ok(started.id)
    }

    /// The session's status; `None` once the user deleted it. Only the agent's own 404 (a JSON
    /// error) counts as that: the system's, for an agent that isn't there, is an error.
    pub async fn status(&self, user: i64, id: i64) -> Result<Option<Status>, String> {
        let response = self
            .request(reqwest::Method::GET, &format!("/sessions/{id}?user={user}"))?
            .send()
            .await
            .map_err(|err| format!("couldn't reach {}: {err}", self.package))?;
        let status = response.status();
        if status == reqwest::StatusCode::NOT_FOUND {
            let body: Value = response.json().await.unwrap_or_default();
            return match body["error"].as_str() {
                Some(_) => Ok(None),
                None => Err(format!("{} isn't there", self.package)),
            };
        }
        if !status.is_success() {
            return Err(self.failed(response).await);
        }
        response
            .json()
            .await
            .map(Some)
            .map_err(|err| format!("couldn't read {}'s answer: {err}", self.package))
    }
}
