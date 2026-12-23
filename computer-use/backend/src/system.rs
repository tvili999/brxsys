//! Talking to the brxsys system: the container gets its address and a token in BRXSYS_URL and
//! BRXSYS_TOKEN, and its name in BRXSYS_PKG_NAME. The page's own pages are registered with it, and
//! the packages this one works with (the environments' core and the agent) are looked up there.

use std::{env, time::Duration};

use serde::{Deserialize, Serialize};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Starting a session asks the agent's providers for their models first, which may take a while.
const CALL_TIMEOUT: Duration = Duration::from_secs(30);

/// The label of the environments' core package (`environment`).
pub const ENVIRONMENT_LABEL: &str = "brxsys.environment-core";

#[derive(Clone)]
pub struct System {
    /// The system's address without a trailing slash, and the package's token.
    target: Option<(String, String)>,
    pub http: reqwest::Client,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    #[serde(default)]
    status: String,
}

impl System {
    pub fn from_env() -> Self {
        let target = non_empty("BRXSYS_URL")
            .map(|url| url.trim_end_matches('/').to_owned())
            .zip(non_empty("BRXSYS_TOKEN"));
        if target.is_none() {
            tracing::warn!("BRXSYS_URL or BRXSYS_TOKEN isn't set; the page can't find the agent");
        }
        Self::new(target)
    }

    /// A system at `url`, e.g. a fake one in tests.
    #[cfg(test)]
    pub fn at(url: &str) -> Self {
        Self::new(Some((url.trim_end_matches('/').into(), "token".into())))
    }

    fn new(target: Option<(String, String)>) -> Self {
        Self {
            target,
            http: reqwest::Client::builder()
                .connect_timeout(CONNECT_TIMEOUT)
                .timeout(CALL_TIMEOUT)
                .build()
                .expect("failed to build the HTTP client"),
        }
    }

    /// A request to `path` on the system (e.g. `/api/packages`, `/pkg/agent/...`), with the
    /// package's token.
    pub fn request(
        &self,
        method: reqwest::Method,
        path: &str,
    ) -> Result<reqwest::RequestBuilder, String> {
        let (url, token) = self
            .target
            .as_ref()
            .ok_or("the package doesn't know where the system is")?;
        Ok(self
            .http
            .request(method, format!("{url}{path}"))
            .bearer_auth(token))
    }

    /// Whether a package of this name is installed (or tunnelled in).
    pub async fn has_package(&self, name: &str) -> Result<bool, String> {
        let response = self
            .request(reqwest::Method::GET, &format!("/api/packages/{name}"))?
            .send()
            .await
            .map_err(|err| format!("couldn't reach the system: {err}"))?;
        match response.status() {
            reqwest::StatusCode::NOT_FOUND => Ok(false),
            status if status.is_success() => Ok(true),
            status => Err(format!("the system answered {status}")),
        }
    }

    /// The name of the package with `label`, a running one first, if there's one.
    pub async fn find_package(&self, label: &str) -> Result<Option<String>, String> {
        let response = self
            // `<label>=1`, its `=` escaped.
            .request(
                reqwest::Method::GET,
                &format!("/api/packages?label={label}%3D1"),
            )?
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|err| format!("couldn't list the packages: {err}"))?;
        let packages: Vec<Package> = response
            .json()
            .await
            .map_err(|err| format!("couldn't read the packages: {err}"))?;
        let running = packages
            .iter()
            .position(|package| package.status == "running");
        Ok(running
            .or((!packages.is_empty()).then_some(0))
            .map(|index| packages[index].name.clone()))
    }
}

/// Whether an environment is there, and has a desktop.
#[derive(Debug, PartialEq, Eq)]
pub enum Desktop {
    /// It has one.
    Yes,
    /// It's there, without one.
    No,
    /// There's no environment with the name.
    Missing,
}

/// What the core's name check answers (`NameCheck` in the provider API), as far as needed here.
#[derive(Deserialize)]
struct NameCheck {
    available: bool,
    owner: Option<String>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct EnvironmentList {
    #[serde(default)]
    environments: Vec<ProviderEnvironment>,
}

#[derive(Deserialize)]
struct ProviderEnvironment {
    name: String,
    #[serde(default)]
    capabilities: Capabilities,
}

#[derive(Deserialize, Default)]
struct Capabilities {
    #[serde(default)]
    desktop: bool,
}

impl System {
    /// GETs `path` on the system and reads its JSON, saying what went wrong as a sentence.
    async fn get_json<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        what: &str,
    ) -> Result<T, String> {
        self.request(reqwest::Method::GET, path)?
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|err| format!("couldn't ask {what}: {err}"))?
            .json()
            .await
            .map_err(|err| format!("couldn't read {what}'s answer: {err}"))
    }

    /// Whether the environment `name` is there with a desktop: the environments' core (`core`)
    /// names the provider that has it (its name check takes package calls, its list only the
    /// user's), and the provider's list says what it can do (as the core's own list would).
    pub async fn desktop(&self, core: &str, name: &str) -> Result<Desktop, String> {
        let check: NameCheck = self
            .get_json(&format!("/pkg/{core}/env/v1/names/{name}"), core)
            .await?;
        let owner = match check.owner {
            Some(owner) => owner,
            None if check.available => return Ok(Desktop::Missing),
            // The providers couldn't be listed.
            None => {
                return Err(check
                    .error
                    .unwrap_or_else(|| format!("{core} couldn't look the environment up")));
            }
        };
        let list: EnvironmentList = self
            .get_json(&format!("/pkg/{owner}/env/v1/environments"), &owner)
            .await?;
        Ok(
            match list.environments.iter().find(|env| env.name == name) {
                Some(env) if env.capabilities.desktop => Desktop::Yes,
                Some(_) => Desktop::No,
                None => Desktop::Missing,
            },
        )
    }
}

#[derive(Serialize)]
struct Page<'a> {
    package: &'a str,
    /// `page` (can be pinned in the shell) or `settings` (a section of the app's settings).
    kind: &'a str,
    path: &'a str,
    title: &'a str,
}

/// The pages this app shows in the system: kind, path and title.
const PAGES: &[(&str, &str, &str)] = &[("page", "/", "Computer use")];

/// Registers the app's pages, retrying until the system takes them: it may not be up yet, or the
/// dev tunnel may still be connecting. Registering is idempotent, so this runs on every start.
pub async fn register_pages() {
    let (Some(url), Some(token), Some(package)) = (
        non_empty("BRXSYS_URL"),
        non_empty("BRXSYS_TOKEN"),
        non_empty("BRXSYS_PKG_NAME"),
    ) else {
        tracing::warn!(
            "BRXSYS_URL, BRXSYS_TOKEN or BRXSYS_PKG_NAME isn't set; not registering pages"
        );
        return;
    };
    let client = reqwest::Client::new();
    let endpoint = format!("{}/api/pages", url.trim_end_matches('/'));

    for &(kind, path, title) in PAGES {
        let mut delay = Duration::from_secs(1);
        loop {
            let result = client
                .put(&endpoint)
                .bearer_auth(&token)
                .json(&Page {
                    package: &package,
                    kind,
                    path,
                    title,
                })
                .send()
                .await
                .and_then(reqwest::Response::error_for_status);
            match result {
                Ok(_) => {
                    tracing::info!(kind, path, title, "registered page");
                    break;
                }
                Err(err) => {
                    tracing::warn!(path, %err, retry_in = ?delay, "couldn't register page");
                    tokio::time::sleep(delay).await;
                    delay = (delay * 2).min(Duration::from_secs(30));
                }
            }
        }
    }
}

pub fn non_empty(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.is_empty())
}

/// This package's name where it's installed (e.g. `dev_computer-use` through a dev tunnel).
pub fn package() -> String {
    non_empty("BRXSYS_PKG_NAME").unwrap_or_else(|| "computer-use".into())
}
