//! The environments and who has them: the core finds providers by their label through the system
//! (see `brxsys-environment-provider-api`), asks each for its environments, and keeps the names
//! unique. Tool calls, shells and files then go to the provider that has the name: the core runs
//! nothing itself.
//!
//! A provider that can't be reached keeps the environments it had, shown `unavailable` with why,
//! so their names stay its own. When two providers have the same name, the one that had it first
//! keeps it (or, new to both, the provider whose package name sorts first); the other's shows as an
//! error, with why, and can't be used until one of them is renamed or deleted.

use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use brxsys_environment_provider_api::{
    ENVIRONMENTS_PATH, Environment, EnvironmentList, LABEL, LIST_TIMEOUT_SECS, NameCheck, Status,
    VERSION, valid_name, valid_ui_path,
};
use futures_util::future::join_all;
use serde::{Serialize, de::DeserializeOwned};

use crate::system_api::SystemApi;

/// How often the core asks the providers on its own.
pub const REFRESH_EVERY: Duration = Duration::from_secs(5);
/// A list this fresh is good enough for a page load or a tool call.
const FRESH: Duration = Duration::from_secs(1);

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ProviderView {
    /// The provider's package (or tunnel).
    pub package: String,
    /// Its name for people.
    pub name: String,
    /// Its create iframe's path in its package, when it makes environments.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub create_url: Option<String>,
    /// Why it can't be reached, when it can't.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct EnvironmentView {
    /// The provider's package.
    pub provider: String,
    pub provider_name: String,
    #[serde(flatten)]
    pub environment: Environment,
    /// Set when another provider has the name: this one isn't used, with why.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conflict: Option<String>,
}

/// What the core knows: providers by package name, environments by name (and provider).
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub providers: Vec<ProviderView>,
    pub environments: Vec<EnvironmentView>,
    /// Why the providers couldn't be listed at all, e.g. the system doesn't answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Snapshot {
    /// The environment that has `name` (not one that clashes with it).
    pub fn owned(&self, name: &str) -> Option<&EnvironmentView> {
        self.environments
            .iter()
            .find(|view| view.environment.name == name && view.conflict.is_none())
    }
}

pub struct Registry {
    pub system: SystemApi,
    snapshot: Mutex<Snapshot>,
    /// When the last refresh finished; one runs at a time.
    refreshed: tokio::sync::Mutex<Option<Instant>>,
}

impl Registry {
    pub fn new(system: SystemApi) -> Self {
        Self {
            system,
            snapshot: Mutex::default(),
            refreshed: tokio::sync::Mutex::new(None),
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        self.snapshot.lock().unwrap().clone()
    }

    /// Asks the providers again, unless that was just done.
    pub async fn fresh(&self) -> Snapshot {
        self.newer_than(FRESH).await
    }

    /// Asks the providers again, unless that was done within `age` (zero: now, after any
    /// refresh under way).
    pub async fn newer_than(&self, age: Duration) -> Snapshot {
        let mut refreshed = self.refreshed.lock().await;
        if refreshed.is_none_or(|at| at.elapsed() >= age) {
            self.refresh().await;
            *refreshed = Some(Instant::now());
        }
        self.snapshot()
    }

    /// Asks the providers every [`REFRESH_EVERY`], in the background.
    pub fn refresh_regularly(self: &std::sync::Arc<Self>) {
        let registry = std::sync::Arc::clone(self);
        tokio::spawn(async move {
            let mut every = tokio::time::interval(REFRESH_EVERY);
            loop {
                every.tick().await;
                registry.fresh().await;
            }
        });
    }

    pub async fn refresh(&self) {
        let previous = self.snapshot();
        let next = match self.system.packages(LABEL, VERSION).await {
            Ok(packages) => {
                let mut packages: Vec<String> = packages.into_iter().map(|p| p.name).collect();
                packages.sort();
                packages.dedup();
                let lists = join_all(packages.iter().map(|package| self.list(package))).await;
                merge(&previous, packages.into_iter().zip(lists).collect(), None)
            }
            Err(err) => {
                tracing::warn!(%err, "couldn't list the environment providers");
                let error = format!("couldn't list the providers: {err}");
                // Everyone keeps what they had, unavailable.
                let lists = previous
                    .providers
                    .iter()
                    .map(|provider| (provider.package.clone(), Err(error.clone())))
                    .collect();
                merge(&previous, lists, Some(error))
            }
        };
        *self.snapshot.lock().unwrap() = next;
    }

    /// A provider's environments.
    async fn list(&self, package: &str) -> Result<EnvironmentList, String> {
        let (url, token) = self.system.system()?;
        let response = self
            .system
            .http
            .get(format!("{url}/pkg/{package}{ENVIRONMENTS_PATH}"))
            .timeout(Duration::from_secs(LIST_TIMEOUT_SECS))
            .bearer_auth(token)
            .send()
            .await
            .map_err(|err| describe(&err))?;
        let list: EnvironmentList = answer(response).await?;
        Ok(list)
    }

    /// Calls the provider `package` at `path` with `body` (JSON), waiting up to `timeout`.
    pub async fn post<B: Serialize, T: DeserializeOwned>(
        &self,
        package: &str,
        path: &str,
        body: &B,
        timeout: Duration,
    ) -> Result<T, String> {
        let response = self.send(package, path, body, timeout).await?;
        answer(response).await
    }

    /// As [`Self::post`], for calls that answer nothing.
    pub async fn post_empty<B: Serialize>(
        &self,
        package: &str,
        path: &str,
        body: &B,
        timeout: Duration,
    ) -> Result<(), String> {
        self.send(package, path, body, timeout).await.map(drop)
    }

    async fn send<B: Serialize>(
        &self,
        package: &str,
        path: &str,
        body: &B,
        timeout: Duration,
    ) -> Result<reqwest::Response, String> {
        let (url, token) = self.system.system()?;
        let response = self
            .system
            .http
            .post(format!("{url}/pkg/{package}{path}"))
            .timeout(timeout)
            .bearer_auth(token)
            .json(body)
            .send()
            .await
            .map_err(|err| describe(&err))?;
        if response.status().is_success() {
            Ok(response)
        } else {
            Err(error_of(response).await)
        }
    }

    /// Whether a new environment may be called `name`.
    pub async fn check_name(&self, name: &str) -> NameCheck {
        let snapshot = self.fresh().await;
        let refuse = |error: String, owner: Option<String>| NameCheck {
            name: name.into(),
            available: false,
            owner,
            error: Some(error),
        };
        if !valid_name(name) {
            return refuse(
                "a name is 1 to 63 lowercase letters, digits and dashes, starting with a letter \
                 and not ending with a dash"
                    .into(),
                None,
            );
        }
        if let Some(view) = snapshot
            .environments
            .iter()
            .find(|view| view.environment.name == name)
        {
            return refuse(
                format!(
                    "{name} is taken: {} has an environment with that name",
                    label(&view.provider_name, &view.provider)
                ),
                Some(view.provider.clone()),
            );
        }
        if let Some(error) = snapshot.error {
            return refuse(error, None);
        }
        NameCheck {
            name: name.into(),
            available: true,
            owner: None,
            error: None,
        }
    }
}

/// The next snapshot, from each listed provider's answer (or why it didn't answer).
fn merge(
    previous: &Snapshot,
    lists: Vec<(String, Result<EnvironmentList, String>)>,
    error: Option<String>,
) -> Snapshot {
    let mut providers = Vec::new();
    let mut environments: Vec<EnvironmentView> = Vec::new();
    for (package, list) in lists {
        let known = previous.providers.iter().find(|p| p.package == package);
        match list {
            Ok(list) => {
                let name = if list.name.trim().is_empty() {
                    package.clone()
                } else {
                    list.name.trim().to_owned()
                };
                for mut environment in list.environments {
                    if !valid_name(&environment.name) || !valid_ui_path(&environment.detail_url) {
                        tracing::warn!(
                            provider = package,
                            name = environment.name,
                            "ignoring an environment with an invalid name or detail URL"
                        );
                        continue;
                    }
                    // A screen page is for an environment with a screen, and in the provider.
                    if !environment.capabilities.desktop
                        || !environment.screen_url.as_deref().is_some_and(valid_ui_path)
                    {
                        environment.screen_url = None;
                    }
                    if environments.iter().any(|view| {
                        view.provider == package && view.environment.name == environment.name
                    }) {
                        continue;
                    }
                    environments.push(EnvironmentView {
                        provider: package.clone(),
                        provider_name: name.clone(),
                        environment,
                        conflict: None,
                    });
                }
                providers.push(ProviderView {
                    package,
                    name,
                    create_url: list.create_url.filter(|url| valid_ui_path(url)),
                    error: None,
                });
            }
            Err(err) => {
                tracing::debug!(provider = package, %err, "provider unavailable");
                let name = known.map_or_else(|| package.clone(), |p| p.name.clone());
                let reason = format!("{name} can't be reached: {err}");
                for view in previous
                    .environments
                    .iter()
                    .filter(|view| view.provider == package)
                {
                    let mut view = view.clone();
                    view.environment.status = Status::Unavailable;
                    view.environment.ready = false;
                    view.environment.reason = Some(reason.clone());
                    view.conflict = None;
                    environments.push(view);
                }
                providers.push(ProviderView {
                    package,
                    name,
                    create_url: None,
                    error: Some(err),
                });
            }
        }
    }

    // One owner per name: whoever had it, else the first provider (they're sorted).
    let mut owners: HashMap<String, String> = HashMap::new();
    for view in &environments {
        let name = &view.environment.name;
        let had = previous.owned(name).map(|old| old.provider.as_str());
        let owner = owners
            .entry(name.clone())
            .or_insert_with(|| view.provider.clone());
        if had == Some(view.provider.as_str()) {
            *owner = view.provider.clone();
        }
    }
    for view in &mut environments {
        let owner = &owners[&view.environment.name];
        if *owner != view.provider {
            // By package too: two providers may have the same name for people.
            let owner_label = providers
                .iter()
                .find(|p| p.package == *owner)
                .map_or_else(|| owner.clone(), |p| label(&p.name, &p.package));
            let why = format!(
                "{owner_label} has an environment called {} too, and it's that one's name: rename \
                 or delete one of them",
                view.environment.name
            );
            view.environment.ready = false;
            // An unreachable provider's stays unavailable, with why: that's what to fix first.
            if view.environment.status != Status::Unavailable {
                view.environment.status = Status::Error;
                view.environment.reason = Some(why.clone());
            }
            view.conflict = Some(why);
        }
    }
    environments.sort_by(|a, b| {
        (&a.environment.name, a.conflict.is_some(), &a.provider).cmp(&(
            &b.environment.name,
            b.conflict.is_some(),
            &b.provider,
        ))
    });
    Snapshot {
        providers,
        environments,
        error,
    }
}

/// A provider as people tell it apart: its name and its package, or the package when they're the
/// same.
pub fn label(name: &str, package: &str) -> String {
    if name == package {
        package.to_owned()
    } else {
        format!("{name} ({package})")
    }
}

/// A provider's answer, or the error it gave.
async fn answer<T: DeserializeOwned>(response: reqwest::Response) -> Result<T, String> {
    if !response.status().is_success() {
        return Err(error_of(response).await);
    }
    response
        .json()
        .await
        .map_err(|err| format!("the provider's answer isn't valid: {err}"))
}

/// The provider's `{ "error": "..." }`, else the HTTP status.
async fn error_of(response: reqwest::Response) -> String {
    let status = response.status();
    let body: Option<serde_json::Value> = response.json().await.ok();
    body.as_ref()
        .and_then(|body| body["error"].as_str())
        .filter(|error| !error.is_empty())
        .map_or_else(|| format!("the provider answered {status}"), str::to_owned)
}

fn describe(err: &reqwest::Error) -> String {
    if err.is_timeout() {
        "the provider didn't answer in time".into()
    } else if err.is_connect() {
        "couldn't connect to the system".into()
    } else {
        err.to_string()
    }
}

#[cfg(test)]
mod tests {
    use brxsys_environment_provider_api::Capabilities;

    use super::*;

    fn env(name: &str) -> Environment {
        Environment {
            name: name.into(),
            status: Status::Running,
            reason: None,
            ready: true,
            details: vec![],
            capabilities: Capabilities::default(),
            detail_url: format!("/environments/{name}"),
            screen_url: None,
        }
    }

    fn list(name: &str, environments: &[&str]) -> Result<EnvironmentList, String> {
        Ok(EnvironmentList {
            name: name.into(),
            create_url: Some("/create".into()),
            environments: environments.iter().map(|e| env(e)).collect(),
        })
    }

    #[test]
    fn keeps_names_unique_and_with_who_had_them() {
        let first = merge(
            &Snapshot::default(),
            vec![
                ("b".into(), list("B", &["dev", "web"])),
                ("c".into(), list("", &["db"])),
            ],
            None,
        );
        assert_eq!(first.owned("dev").unwrap().provider, "b");
        assert_eq!(first.owned("db").unwrap().provider_name, "c");

        // `a` sorts first, but `b` had dev.
        let second = merge(
            &first,
            vec![
                ("a".into(), list("A", &["dev", "Bad", "new"])),
                ("b".into(), list("B", &["dev", "web"])),
            ],
            None,
        );
        assert_eq!(second.owned("dev").unwrap().provider, "b");
        let clash = second
            .environments
            .iter()
            .find(|view| view.provider == "a" && view.environment.name == "dev")
            .unwrap();
        assert_eq!(clash.environment.status, Status::Error);
        assert!(!clash.environment.ready);
        assert!(
            clash
                .conflict
                .as_ref()
                .unwrap()
                .contains("B (b) has an environment called dev")
        );
        // Invalid names are left out, a provider that's gone takes its environments along.
        assert!(
            second
                .environments
                .iter()
                .all(|view| view.environment.name != "Bad")
        );
        assert!(second.owned("db").is_none());
        assert_eq!(second.owned("new").unwrap().provider, "a");
    }

    #[test]
    fn passes_on_screen_urls_only_for_desktops_in_the_provider() {
        let screen = |name: &str, desktop: bool, url: &str| Environment {
            capabilities: Capabilities {
                desktop,
                ..Capabilities::default()
            },
            screen_url: Some(url.into()),
            ..env(name)
        };
        let snapshot = merge(
            &Snapshot::default(),
            vec![(
                "a".into(),
                Ok(EnvironmentList {
                    name: "A".into(),
                    create_url: None,
                    environments: vec![
                        screen("desk", true, "/environments/desk/screen-only"),
                        screen("plain", false, "/environments/plain/screen-only"),
                        screen("away", true, "//evil.example/screen"),
                        env("none"),
                    ],
                }),
            )],
            None,
        );
        let url = |name: &str| snapshot.owned(name).unwrap().environment.screen_url.clone();
        assert_eq!(url("desk").as_deref(), Some("/environments/desk/screen-only"));
        // Left out, but the environment stays.
        assert_eq!(url("plain"), None);
        assert_eq!(url("away"), None);
        assert_eq!(url("none"), None);
        let wire = serde_json::to_value(&snapshot).unwrap();
        assert_eq!(
            wire["environments"][1]["screen_url"],
            "/environments/desk/screen-only"
        );
        assert!(wire["environments"][2].get("screen_url").is_none());
    }

    #[test]
    fn keeps_an_unreachable_providers_environments_unavailable() {
        let first = merge(
            &Snapshot::default(),
            vec![("b".into(), list("B", &["dev"]))],
            None,
        );
        let second = merge(
            &first,
            vec![
                ("a".into(), list("A", &["dev"])),
                ("b".into(), Err("connection refused".into())),
            ],
            None,
        );
        let dev = second.owned("dev").unwrap();
        assert_eq!(dev.provider, "b");
        assert_eq!(dev.environment.status, Status::Unavailable);
        assert_eq!(
            dev.environment.reason.as_deref(),
            Some("B can't be reached: connection refused")
        );
        let provider = second.providers.iter().find(|p| p.package == "b").unwrap();
        assert_eq!(provider.error.as_deref(), Some("connection refused"));
        assert_eq!(provider.create_url, None);
    }

    #[test]
    fn keeps_an_unreachable_clash_losers_environment_unavailable() {
        let first = merge(
            &Snapshot::default(),
            vec![
                ("a".into(), list("Test", &["dev"])),
                ("b".into(), list("Test", &["dev"])),
            ],
            None,
        );
        let second = merge(
            &first,
            vec![
                ("a".into(), list("Test", &["dev"])),
                ("b".into(), Err("connection refused".into())),
            ],
            None,
        );
        let loser = second
            .environments
            .iter()
            .find(|view| view.provider == "b")
            .unwrap();
        assert_eq!(loser.environment.status, Status::Unavailable);
        assert_eq!(
            loser.environment.reason.as_deref(),
            Some("Test can't be reached: connection refused")
        );
        // The clash names the owner by its package: both are called Test.
        assert!(
            loser
                .conflict
                .as_deref()
                .unwrap()
                .starts_with("Test (a) has an environment called dev")
        );
        assert_eq!(second.owned("dev").unwrap().provider, "a");
    }
}
