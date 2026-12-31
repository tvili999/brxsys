//! Pages of other packages, shown as tabs of tasks (see `brxsys-task-view-api`). The packages are
//! found by their label through the system and asked for their views in the background, so nobody
//! waits for them: the page gets what was last known, and hears on the event stream when it changed.
//!
//! What they answer is a stranger's: anything off is left out, with why in the log.

use std::{
    collections::BTreeMap,
    env,
    time::{Duration, Instant},
};

use axum::{Json, Router, extract::State, routing::get};
use brxsys_task_view_api::{
    LABEL, LIST_TIMEOUT_SECS, MAX_ANSWER_BYTES, MAX_VIEWS, TaskView, VERSION, VIEWS_PATH,
};
use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::{sync::watch, time::MissedTickBehavior};

use crate::{AppState, user::User};

const REFRESH_EVERY: Duration = Duration::from_secs(5);
const SYSTEM_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a package that stopped answering keeps its views. A tab that goes takes what's written
/// in it along, which a restart of its package shouldn't do.
const KEPT_FOR: Duration = Duration::from_secs(30);

/// A view, with the package it's from.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct PackageView {
    package: String,
    #[serde(flatten)]
    view: TaskView,
}

/// The views there are, by package. None until the packages were asked for the first time.
#[derive(Clone, Default)]
pub struct TaskViews(watch::Sender<Option<Vec<PackageView>>>);

impl TaskViews {
    /// Tells of changes from now on.
    pub fn subscribe(&self) -> watch::Receiver<Option<Vec<PackageView>>> {
        self.0.subscribe()
    }

    pub fn set(&self, views: Vec<PackageView>) {
        self.0.send_if_modified(|known| {
            let changed = known.as_ref() != Some(&views);
            *known = Some(views);
            changed
        });
    }

    /// Asks the packages every [`REFRESH_EVERY`], for as long as the kanban runs.
    pub async fn follow(self) {
        let Some(system) = System::from_env() else {
            tracing::warn!(
                "BRXSYS_URL or BRXSYS_TOKEN isn't set; no package can add tabs to tasks"
            );
            return self.set(Vec::new());
        };
        let mut found = Found::default();
        let mut every = tokio::time::interval(REFRESH_EVERY);
        every.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            every.tick().await;
            self.refresh(&system, &mut found).await;
        }
    }

    async fn refresh(&self, system: &System, found: &mut Found) {
        let packages = match system.packages().await {
            Ok(packages) => packages,
            // Says nothing about the packages: they keep what they have.
            Err(err) => return tracing::warn!(%err, "couldn't list the packages with task views"),
        };
        let answers = join_all(packages.into_iter().map(|package| async {
            let answer = system.views(&package).await;
            (package, answer)
        }))
        .await;
        self.set(found.take(answers, Instant::now()));
    }
}

pub fn router() -> Router<AppState> {
    Router::new().route("/task-views", get(list))
}

/// The views, or null while they aren't known yet; the event stream tells when they are.
async fn list(_: User, State(state): State<AppState>) -> Json<Option<Vec<PackageView>>> {
    Json(state.views.0.borrow().clone())
}

/// A package's usable views, and what's wrong with the others, if anything.
#[derive(Debug)]
struct Answer {
    views: Vec<TaskView>,
    problem: Option<String>,
}

/// What each package answered last.
#[derive(Default)]
struct Found(BTreeMap<String, Known>);

#[derive(Default)]
struct Known {
    views: Vec<TaskView>,
    /// When it last gave a list.
    answered: Option<Instant>,
    /// Kept so that the log says it once, not at every refresh.
    problem: Option<String>,
}

impl Found {
    /// Takes the answers of all the packages there are, and gives the views to show.
    fn take(
        &mut self,
        answers: Vec<(String, Result<Answer, String>)>,
        now: Instant,
    ) -> Vec<PackageView> {
        let mut before = std::mem::take(&mut self.0);
        for (package, answer) in answers {
            let old = before.remove(&package).unwrap_or_default();
            let known = match answer {
                Ok(Answer { views, problem }) => Known {
                    views,
                    answered: Some(now),
                    problem,
                },
                Err(problem) => {
                    let keeps = |at| now.duration_since(at) < KEPT_FOR;
                    Known {
                        views: match old.answered.is_some_and(keeps) {
                            true => old.views,
                            false => Vec::new(),
                        },
                        answered: old.answered,
                        problem: Some(problem),
                    }
                }
            };
            if known.problem != old.problem {
                match &known.problem {
                    Some(problem) => {
                        tracing::warn!(
                            package,
                            problem,
                            "something is wrong with a package's task views"
                        );
                    }
                    None => tracing::info!(package, "the package's task views are fine again"),
                }
            }
            self.0.insert(package, known);
        }
        let views = self.0.iter().flat_map(|(package, known)| {
            known.views.iter().map(|view| PackageView {
                package: package.clone(),
                view: view.clone(),
            })
        });
        views.collect()
    }
}

/// Reads a package's list. A wrong view doesn't take the others along.
fn read(body: &[u8]) -> Result<Answer, String> {
    let list: Vec<Value> = serde_json::from_slice(body)
        .map_err(|err| format!("its answer isn't a list of views: {err}"))?;
    let mut views: Vec<TaskView> = Vec::new();
    let mut problems = Vec::new();
    for (at, value) in list.into_iter().enumerate() {
        if at == MAX_VIEWS {
            problems.push(format!("it has more than {MAX_VIEWS} views"));
            break;
        }
        let problem = match serde_json::from_value::<TaskView>(value) {
            Err(err) => err.to_string(),
            Ok(view) => match view.problem() {
                Some(problem) => problem.to_owned(),
                None if views.iter().any(|other| other.name == view.name) => {
                    "another one has its name".to_owned()
                }
                None => {
                    views.push(view);
                    continue;
                }
            },
        };
        problems.push(format!("view {}: {problem}", at + 1));
    }
    Ok(Answer {
        views,
        problem: (!problems.is_empty()).then(|| problems.join("; ")),
    })
}

/// The system the kanban runs in, and its packages behind it.
struct System {
    url: String,
    token: String,
    http: reqwest::Client,
}

#[derive(Deserialize)]
struct Package {
    name: String,
}

impl System {
    fn from_env() -> Option<Self> {
        let var = |name| env::var(name).ok().filter(|value| !value.is_empty());
        Some(Self::new(&var("BRXSYS_URL")?, var("BRXSYS_TOKEN")?))
    }

    fn new(url: &str, token: String) -> Self {
        // reqwest's TLS needs a crypto provider (see main.rs); tests build one without main.
        let _ = rustls::crypto::ring::default_provider().install_default();
        Self {
            url: url.trim_end_matches('/').to_owned(),
            token,
            http: reqwest::Client::builder()
                // A package mustn't send the kanban's calls elsewhere.
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .expect("failed to build the HTTP client"),
        }
    }

    async fn packages(&self) -> Result<Vec<String>, String> {
        let url = format!("{}/api/packages?label={LABEL}={VERSION}", self.url);
        let request = self.http.get(url).bearer_auth(&self.token);
        let response = request
            .timeout(SYSTEM_TIMEOUT)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|err| err.to_string())?;
        let packages: Vec<Package> = response.json().await.map_err(|err| err.to_string())?;
        Ok(packages.into_iter().map(|package| package.name).collect())
    }

    async fn views(&self, package: &str) -> Result<Answer, String> {
        // Without the kanban's token, which the system would pass on to the package.
        let request = self
            .http
            .get(format!("{}/pkg/{package}{VIEWS_PATH}", self.url));
        let describe = |err: reqwest::Error| match err.is_timeout() {
            true => format!("it didn't answer within {LIST_TIMEOUT_SECS} seconds"),
            false => err.to_string(),
        };
        let mut response = request
            .timeout(Duration::from_secs(LIST_TIMEOUT_SECS))
            .send()
            .await
            .map_err(describe)?;
        if response.status() != reqwest::StatusCode::OK {
            return Err(format!("it answered {}", response.status()));
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(describe)? {
            body.extend_from_slice(&chunk);
            if body.len() > MAX_ANSWER_BYTES {
                return Err(format!("its answer is over {MAX_ANSWER_BYTES} bytes"));
            }
        }
        read(&body)
    }
}

#[cfg(test)]
mod tests {
    use axum::{
        http::{HeaderMap, StatusCode, header::LOCATION},
        response::IntoResponse,
    };
    use serde_json::json;

    use super::*;

    fn view(name: &str) -> Value {
        json!({ "name": name, "title": name, "path": "/task", "needs": ["mr"] })
    }

    fn names(views: &[PackageView]) -> Vec<String> {
        let name = |of: &PackageView| format!("{}/{}", of.package, of.view.name);
        views.iter().map(name).collect()
    }

    #[test]
    fn leaves_out_only_the_wrong_views() {
        let list = json!([
            view("a"), 7, null, { "name": "b" }, view("a"), view("C"),
            { "name": "d", "title": "D", "path": "/../agent/" },
            { "name": "e", "title": "E", "path": "/", "needs": "mr" },
            view("f"),
        ]);
        let answer = read(list.to_string().as_bytes()).unwrap();
        let names: Vec<_> = answer.views.iter().map(|view| view.name.as_str()).collect();
        assert_eq!(names, ["a", "f"]);
        let problem = answer.problem.unwrap();
        for at in 2..=8 {
            assert!(problem.contains(&format!("view {at}: ")), "{at}: {problem}");
        }

        let many: Vec<_> = (0..500).map(|n| view(&format!("v{n}"))).collect();
        let answer = read(json!(many).to_string().as_bytes()).unwrap();
        assert_eq!(answer.views.len(), MAX_VIEWS);
        for nonsense in ["", "<html>", "{}", "null", "[", "\"a\""] {
            assert!(read(nonsense.as_bytes()).is_err(), "{nonsense}");
        }
        assert!(read(b"[]").unwrap().problem.is_none());
    }

    #[test]
    fn a_package_that_stops_answering_keeps_its_views_for_a_while() {
        let good = |name| Ok(read(json!([view(name)]).to_string().as_bytes()).unwrap());
        let start = Instant::now();
        let mut found = Found::default();
        let answers = vec![("b".into(), good("x")), ("a".into(), good("y"))];
        assert_eq!(names(&found.take(answers, start)), ["a/y", "b/x"]);

        let down = || vec![("a".into(), good("y")), ("b".into(), Err("down".into()))];
        let soon = start + KEPT_FOR / 2;
        assert_eq!(names(&found.take(down(), soon)), ["a/y", "b/x"]);
        assert_eq!(names(&found.take(down(), start + KEPT_FOR)), ["a/y"]);
        // Back again, then uninstalled.
        assert_eq!(
            names(&found.take(vec![("b".into(), good("x"))], soon)),
            ["b/x"]
        );
        assert!(found.take(vec![], soon).is_empty());
    }

    /// A system with packages that answer well, badly and never.
    async fn system() -> System {
        let listed = |headers: HeaderMap| async move {
            assert_eq!(headers["authorization"], "Bearer secret");
            Json(json!(
                ["good", "gone", "moved", "huge", "slow"].map(|name| json!({ "name": name }))
            ))
        };
        let good = |headers: HeaderMap| async move {
            // The kanban's token isn't for packages.
            assert!(!headers.contains_key("authorization"));
            Json(json!([view("tab")]))
        };
        let app = Router::new()
            .route("/api/packages", get(listed))
            .route("/pkg/good/task-view/v1/views", get(good))
            .route(
                "/pkg/moved/task-view/v1/views",
                get(|| async {
                    let to = [(LOCATION, "/pkg/good/task-view/v1/views")];
                    (StatusCode::FOUND, to).into_response()
                }),
            )
            .route(
                "/pkg/huge/task-view/v1/views",
                get(|| async { " ".repeat(MAX_ANSWER_BYTES + 1) }),
            )
            .route(
                "/pkg/slow/task-view/v1/views",
                get(|| async { std::future::pending::<()>().await }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        System::new(&url, "secret".into())
    }

    #[tokio::test]
    async fn bad_packages_dont_hold_up_the_good_ones() {
        let (views, mut found) = (TaskViews::default(), Found::default());
        let mut changes = views.subscribe();
        let system = system().await;
        views.refresh(&system, &mut found).await;
        assert!(changes.has_changed().unwrap());
        assert_eq!(
            names(changes.borrow_and_update().as_ref().unwrap()),
            ["good/tab"]
        );
        let problem = |package: &str| found.0[package].problem.clone().unwrap();
        assert!(problem("gone").contains("404"));
        assert!(problem("moved").contains("302"));
        assert!(problem("huge").contains("bytes"));
        assert!(problem("slow").contains("3 seconds"));

        // The same again isn't a change, and a system that's away takes nothing.
        views.refresh(&system, &mut found).await;
        let away = System::new("http://127.0.0.1:9", "secret".into());
        views.refresh(&away, &mut found).await;
        assert!(!changes.has_changed().unwrap());
    }
}
