//! The API end to end, against a fake system that lists packages and proxies `/pkg/agent/` to a
//! fake agent, and the environments' core and a provider to fakes, as the real ones do.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

use axum::{
    Json, Router,
    body::Body,
    extract::{Path, Query, State},
    http::{Request, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::{AppState, agent::Agent, app, db, system::System};

#[derive(Default)]
struct Fake {
    /// The packages the system has, by name, with their labels.
    packages: BTreeMap<String, Value>,
    /// The agent's sessions: (user, running).
    sessions: BTreeMap<i64, (i64, bool)>,
    /// The bodies the agent was asked to start sessions with.
    started: Vec<Value>,
    /// The provider's environments: whether each has a desktop.
    environments: BTreeMap<String, bool>,
}

/// The provider that has the environments.
const PROVIDER: &str = "incus";

type Shared = Arc<Mutex<Fake>>;

/// The system's proxy: 404 "No such package." as text when the agent isn't installed.
fn agent_missing(fake: &Shared) -> Option<Response> {
    let installed = fake.lock().unwrap().packages.contains_key("agent");
    (!installed).then(|| (StatusCode::NOT_FOUND, "No such package.").into_response())
}

async fn start(State(fake): State<Shared>, Json(body): Json<Value>) -> Response {
    if let Some(response) = agent_missing(&fake) {
        return response;
    }
    // Long enough for starts at the same time to overlap.
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let mut fake = fake.lock().unwrap();
    let id = fake.sessions.keys().last().map_or(1, |last| last + 1);
    let user = body["user"].as_i64().unwrap();
    fake.sessions.insert(id, (user, false));
    fake.started.push(body);
    (StatusCode::CREATED, Json(json!({ "id": id, "url": "/x" }))).into_response()
}

async fn status(
    State(fake): State<Shared>,
    Path(id): Path<i64>,
    Query(query): Query<BTreeMap<String, i64>>,
) -> Response {
    if let Some(response) = agent_missing(&fake) {
        return response;
    }
    let fake = fake.lock().unwrap();
    match fake.sessions.get(&id) {
        Some((user, running)) if Some(user) == query.get("user") => {
            Json(json!({ "id": id, "running": running, "waiting": false })).into_response()
        }
        _ => (StatusCode::NOT_FOUND, Json(json!({ "error": "not found" }))).into_response(),
    }
}

/// The core's name check: which provider has the name.
async fn name_check(State(fake): State<Shared>, Path(name): Path<String>) -> Json<Value> {
    Json(
        match fake.lock().unwrap().environments.contains_key(&name) {
            true => {
                json!({ "name": name, "available": false, "owner": PROVIDER, "error": "taken" })
            }
            false => json!({ "name": name, "available": true }),
        },
    )
}

/// The provider's list.
async fn provider_list(State(fake): State<Shared>) -> Json<Value> {
    let environments: Vec<Value> = fake
        .lock()
        .unwrap()
        .environments
        .iter()
        .map(|(name, desktop)| {
            json!({
                "name": name,
                "status": "running",
                "capabilities": { "terminal": true, "desktop": desktop },
                "detail_url": "/x",
            })
        })
        .collect();
    Json(json!({ "name": "Incus", "environments": environments }))
}

async fn packages(
    State(fake): State<Shared>,
    Query(query): Query<BTreeMap<String, String>>,
) -> Json<Vec<Value>> {
    let label = query
        .get("label")
        .and_then(|label| label.strip_suffix("=1"));
    let fake = fake.lock().unwrap();
    Json(
        fake.packages
            .iter()
            .filter(|(_, labels)| label.is_none_or(|label| labels.get(label).is_some()))
            .map(|(name, _)| json!({ "name": name, "status": "running" }))
            .collect(),
    )
}

async fn package(State(fake): State<Shared>, Path(name): Path<String>) -> Response {
    match fake.lock().unwrap().packages.contains_key(&name) {
        true => Json(json!({ "name": name })).into_response(),
        false => (StatusCode::NOT_FOUND, Json(json!({ "error": "not found" }))).into_response(),
    }
}

/// The app with a fake system that has the agent and the environments' core.
async fn setup() -> (Router, Shared, tempfile::TempDir) {
    let fake: Shared = Arc::default();
    {
        let mut fake = fake.lock().unwrap();
        fake.packages.insert("agent".into(), json!({}));
        fake.packages.insert(
            "dev_environment".into(),
            json!({ "brxsys.environment-core": "1" }),
        );
        for (name, desktop) in [("desk", true), ("other", true), ("server", false)] {
            fake.environments.insert(name.into(), desktop);
        }
    }
    let system = Router::new()
        .route("/api/packages", get(packages))
        .route("/api/packages/{name}", get(package))
        .route("/pkg/agent/api/automations/sessions", post(start))
        .route("/pkg/agent/api/automations/sessions/{id}", get(status))
        .route("/pkg/dev_environment/env/v1/names/{name}", get(name_check))
        .route(
            &format!("/pkg/{PROVIDER}/env/v1/environments"),
            get(provider_list),
        )
        .with_state(Arc::clone(&fake));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, system).await.unwrap() });

    let dir = tempfile::tempdir().unwrap();
    let db = db::open(&dir.path().join("computer-use.db")).await.unwrap();
    let system = System::at(&url);
    let agent = Agent::new("agent".into(), system.clone());
    let state = AppState {
        db,
        system,
        agent,
        starting: Arc::default(),
    };
    (app(state, None), fake, dir)
}

async fn call(
    app: &Router,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
) -> (StatusCode, Value) {
    let mut request = Request::builder().method(method).uri(path);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

const ALICE: &[(&str, &str)] = &[
    ("x-brxsys-user", "1"),
    ("x-brxsys-source-pkg", "computer-use"),
];
const BOB: &[(&str, &str)] = &[
    ("x-brxsys-user", "2"),
    ("x-brxsys-source-pkg", "computer-use"),
];

fn ids(body: &Value) -> Vec<i64> {
    body.as_array()
        .unwrap()
        .iter()
        .map(|session| session["id"].as_i64().unwrap())
        .collect()
}

#[tokio::test]
async fn setup_names_the_packages_or_says_they_are_missing() {
    let (app, fake, _dir) = setup().await;
    let (status, body) = call(&app, "GET", "/api/setup", ALICE).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({ "agent": "agent", "environment": "dev_environment" })
    );

    fake.lock().unwrap().packages.clear();
    let (status, body) = call(&app, "GET", "/api/setup", ALICE).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({ "agent": null, "environment": null }));
}

#[tokio::test]
async fn a_new_session_knows_its_environment_and_is_remembered() {
    let (app, fake, _dir) = setup().await;
    let (status, body) = call(&app, "GET", "/api/environments/desk/sessions", ALICE).await;
    assert_eq!((status, body), (StatusCode::OK, json!([])));

    let (status, first) = call(&app, "POST", "/api/environments/desk/sessions", ALICE).await;
    assert_eq!(status, StatusCode::CREATED, "{first}");
    assert_eq!(first["id"], 1);
    assert_eq!(first["running"], false);
    let started = fake.lock().unwrap().started[0].clone();
    assert_eq!(started["user"], 1);
    assert_eq!(started["reply"], false);
    assert_eq!(started["saved"], true);
    assert_eq!(started["folder"], "Computer use");
    assert_eq!(started["title"], "desk");
    let note = started["text"].as_str().unwrap();
    assert!(note.contains("`desk`"), "{note}");
    assert!(note.contains("computer-use/computer-use"), "{note}");

    let (_, second) = call(&app, "POST", "/api/environments/desk/sessions", ALICE).await;
    call(&app, "POST", "/api/environments/other/sessions", ALICE).await;
    fake.lock().unwrap().sessions.get_mut(&1).unwrap().1 = true;

    // Newest first, with the agent's status, only this environment's.
    let (status, body) = call(&app, "GET", "/api/environments/desk/sessions", ALICE).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ids(&body), [second["id"].as_i64().unwrap(), 1]);
    assert_eq!(body[1]["running"], true);
    assert_eq!(body[0]["running"], false);
    let (_, body) = call(&app, "GET", "/api/environments/other/sessions", ALICE).await;
    assert_eq!(ids(&body), [3]);
    // Someone else's sessions aren't listed.
    let (_, body) = call(&app, "GET", "/api/environments/desk/sessions", BOB).await;
    assert_eq!(body, json!([]));
}

#[tokio::test]
async fn a_deleted_session_is_forgotten_but_not_while_the_agent_is_missing() {
    let (app, fake, _dir) = setup().await;
    call(&app, "POST", "/api/environments/desk/sessions", ALICE).await;
    call(&app, "POST", "/api/environments/desk/sessions", ALICE).await;

    // The agent isn't there: an error, and nothing is forgotten.
    let agent = fake.lock().unwrap().packages.remove("agent").unwrap();
    let (status, body) = call(&app, "GET", "/api/environments/desk/sessions", ALICE).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    let (status, _) = call(&app, "POST", "/api/environments/desk/sessions", ALICE).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    fake.lock().unwrap().packages.insert("agent".into(), agent);
    let (_, body) = call(&app, "GET", "/api/environments/desk/sessions", ALICE).await;
    assert_eq!(ids(&body), [2, 1]);

    // The user deleted one in the agent.
    fake.lock().unwrap().sessions.remove(&1);
    let (_, body) = call(&app, "GET", "/api/environments/desk/sessions", ALICE).await;
    assert_eq!(ids(&body), [2]);
    fake.lock().unwrap().sessions.insert(1, (1, false));
    let (_, body) = call(&app, "GET", "/api/environments/desk/sessions", ALICE).await;
    assert_eq!(ids(&body), [2], "a forgotten session stays forgotten");
}

#[tokio::test]
async fn only_the_user_in_person_with_a_valid_name() {
    let (app, fake, _dir) = setup().await;
    for name in ["Desk", "-desk", "de_sk", "1desk", &"a".repeat(64)] {
        let path = format!("/api/environments/{name}/sessions");
        let (status, _) = call(&app, "POST", &path, ALICE).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{name}");
    }
    let (status, _) = call(&app, "POST", "/api/environments/desk/sessions", &[]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let made_for_user = [
        ("x-brxsys-user", "1"),
        ("x-brxsys-source-pkg", "agent"),
        ("x-brxsys-for-user", "1"),
    ];
    let (status, _) = call(
        &app,
        "POST",
        "/api/environments/desk/sessions",
        &made_for_user,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(&app, "GET", "/api/setup", &made_for_user).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(fake.lock().unwrap().started.is_empty());
}

#[tokio::test]
async fn only_on_an_environment_with_a_desktop() {
    let (app, fake, _dir) = setup().await;
    let (status, body) = call(&app, "POST", "/api/environments/ghost/sessions", ALICE).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let (status, body) = call(&app, "POST", "/api/environments/server/sessions", ALICE).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(fake.lock().unwrap().started.is_empty());
    let (_, body) = call(&app, "GET", "/api/environments/ghost/sessions", ALICE).await;
    assert_eq!(body, json!([]));

    // Without the environments' core, nothing can be checked: nothing is started.
    fake.lock().unwrap().packages.remove("dev_environment");
    let (status, _) = call(&app, "POST", "/api/environments/desk/sessions", ALICE).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(fake.lock().unwrap().started.is_empty());
}

#[tokio::test]
async fn starts_at_the_same_time_make_one_session() {
    let (app, fake, _dir) = setup().await;
    let calls = (0..5).map(|_| call(&app, "POST", "/api/environments/desk/sessions", ALICE));
    let answers = futures_util::future::join_all(calls).await;
    let created = answers
        .iter()
        .filter(|(status, _)| *status == StatusCode::CREATED)
        .count();
    assert_eq!(created, 1, "{answers:?}");
    assert!(
        answers.iter().all(|(_, body)| body["id"] == 1),
        "{answers:?}"
    );
    assert_eq!(fake.lock().unwrap().started.len(), 1);

    // Another user's, or another environment's, at the same time are their own.
    let (bob, other) = tokio::join!(
        call(&app, "POST", "/api/environments/desk/sessions", BOB),
        call(&app, "POST", "/api/environments/other/sessions", ALICE),
    );
    assert_eq!((bob.0, other.0), (StatusCode::CREATED, StatusCode::CREATED));
    assert_ne!(bob.1["id"], other.1["id"]);
    // One after another, each makes its own.
    let (status, _) = call(&app, "POST", "/api/environments/desk/sessions", ALICE).await;
    assert_eq!(status, StatusCode::CREATED);
}

/// The setup command's archive unpacks with `tar` into the skill's scripts, executable, and the
/// skill lists them as its files.
#[tokio::test]
async fn serves_the_scripts_as_the_skill_files_and_one_archive() {
    use std::os::unix::fs::PermissionsExt;

    let (app, _fake, dir) = setup().await;
    let response = app
        .clone()
        .oneshot(
            Request::get("/api/scripts.tar")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "application/x-tar");
    let archive = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let out = dir.path().join("scripts");
    std::fs::create_dir(&out).unwrap();
    std::fs::write(dir.path().join("scripts.tar"), &archive).unwrap();
    let tar = std::process::Command::new("tar")
        .arg("xf")
        .arg(dir.path().join("scripts.tar"))
        .arg("-C")
        .arg(&out)
        .output()
        .unwrap();
    assert!(
        tar.status.success(),
        "{}",
        String::from_utf8_lossy(&tar.stderr)
    );

    let (status, listing) = call(&app, "GET", "/ai/v1/skills", &[]).await;
    assert_eq!(status, StatusCode::OK);
    let files = &listing[0]["files"];
    assert_eq!(
        *files,
        json!(["scripts/setup.sh", "scripts/desk", "scripts/web"])
    );
    let mut unpacked: Vec<String> = std::fs::read_dir(&out)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    unpacked.sort();
    assert_eq!(unpacked, ["desk", "setup.sh", "web"]);
    for file in files.as_array().unwrap() {
        let path = file.as_str().unwrap();
        let response = app
            .clone()
            .oneshot(
                Request::get(format!("/ai/v1/skills/computer-use/{path}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let served = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let name = path.trim_start_matches("scripts/");
        let unpacked = std::fs::read(out.join(name)).unwrap();
        assert!(!served.is_empty());
        assert_eq!(unpacked, served, "{name}");
        let mode = std::fs::metadata(out.join(name))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0o111, "{name} isn't executable");
    }
}

/// The pace of the `web` script (which pages count as one site, and how long it waits), tested in
/// Python with a fake page and clock.
#[test]
fn web_keeps_a_persons_pace() {
    let out = std::process::Command::new("python3")
        .arg("-B")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/web_pace.py"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
