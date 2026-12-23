//! The app against a fake Incus on a unix socket: the provider API (list, files, shells) as the
//! environment core calls it, and the pages' API where it checks things before Incus does any work.

use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use axum::{
    Router,
    body::{Body, Bytes, to_bytes},
    extract::{Path, State},
    http::{HeaderMap, Method, Request, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::get,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use brxsys_environment_provider_api::{
    Capabilities, ENVIRONMENTS_PATH, EnvironmentList, FILE_READ_PATH, FILE_WRITE_PATH,
    MAX_FILE_BYTES, NAMES_PATH, SHELL_LIST_PATH, SHELL_RUN_PATH, SHELL_SEND_PATH, SHELL_WAIT_PATH,
    Status,
};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::{AppState, incus, names, vms};

#[derive(Clone, Debug, PartialEq)]
enum Node {
    File {
        content: Vec<u8>,
        uid: u32,
        gid: u32,
        mode: u32,
    },
    Dir,
    Link(String),
}

fn file(content: &[u8], uid: u32, mode: u32) -> Node {
    Node::File {
        content: content.to_vec(),
        uid,
        gid: uid,
        mode,
    }
}

/// What the fake Incus has: its instances, and the files of `dev` (shared by all of them); and what
/// it was asked to make, change and run.
struct Fake {
    instances: Mutex<Vec<Value>>,
    files: Mutex<BTreeMap<String, Node>>,
    made: Mutex<Vec<Value>>,
    patched: Mutex<Vec<(String, Value)>>,
    /// Whether making an instance is done: then it's there, running, as asked for.
    make_done: AtomicBool,
    /// What the commands run in instances exit with; they go on while it's none.
    exec_return: Mutex<Option<i64>>,
    execs: Mutex<Vec<(String, Value)>>,
}

fn vm(name: &str, status: &str, processes: i64) -> Value {
    json!({
        "name": name,
        "type": "virtual-machine",
        "status": status,
        "created_at": "2026-11-16T01:00:00Z",
        "config": {
            "limits.cpu": "2",
            "limits.memory": "4GiB",
            "user.environment.image": "debian-13",
        },
        "expanded_devices": { "root": { "size": "10GiB" } },
        "state": {
            "processes": processes,
            "network": {
                "lo": { "addresses": [{ "family": "inet", "scope": "local", "address": "127.0.0.1" }] },
                "enp5s0": { "addresses": [
                    { "family": "inet", "scope": "global", "address": "10.0.0.5" },
                    { "family": "inet6", "scope": "link", "address": "fe80::1" },
                ] },
            },
        },
    })
}

impl Fake {
    fn new() -> Self {
        let mut container = vm("box", "Running", 3);
        container["type"] = json!("container");
        container["expanded_devices"] = json!({ "root": {} });
        let files = BTreeMap::from([
            ("/".to_owned(), Node::Dir),
            ("/etc".to_owned(), Node::Dir),
            ("/etc/motd".to_owned(), file(b"hello", 1000, 0o600)),
            ("/etc/link".to_owned(), Node::Link("motd".into())),
            ("/etc/dangling".to_owned(), Node::Link("/nope".into())),
        ]);
        Self {
            instances: Mutex::new(vec![
                vm("dev", "Running", 12),
                vm("boot", "Running", -1),
                vm("off", "Stopped", -1),
                container,
            ]),
            files: Mutex::new(files),
            made: Mutex::default(),
            patched: Mutex::default(),
            make_done: AtomicBool::new(false),
            exec_return: Mutex::default(),
            execs: Mutex::default(),
        }
    }

    fn instance(&self, name: &str) -> Option<Value> {
        let instances = self.instances.lock().unwrap();
        instances.iter().find(|i| i["name"] == name).cloned()
    }

    /// Adds a desktop container whose desktop isn't set up, and the directories the setup writes to.
    fn add_unfinished_desktop(&self, name: &str) {
        let mut container = vm(name, "Running", 3);
        container["type"] = json!("container");
        container["expanded_devices"] = json!({ "root": {} });
        container["config"]["user.environment.image"] = json!("debian-13-desktop");
        container["config"]["user.environment.desktop"] = json!("setup");
        self.instances.lock().unwrap().push(container);
        self.add_setup_dirs();
    }

    fn add_setup_dirs(&self) {
        let mut files = self.files.lock().unwrap();
        for dir in ["/usr", "/usr/local", "/usr/local/sbin", "/var", "/var/log"] {
            files.insert(dir.to_owned(), Node::Dir);
        }
    }

    fn node(&self, path: &str) -> Option<Node> {
        self.files.lock().unwrap().get(path).cloned()
    }
}

fn sync(metadata: Value) -> Response {
    axum::Json(json!({ "type": "sync", "metadata": metadata })).into_response()
}

fn error(code: u16, message: &str) -> Response {
    (
        StatusCode::from_u16(code).unwrap(),
        axum::Json(json!({ "type": "error", "error_code": code, "error": message })),
    )
        .into_response()
}

fn decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            out.push(u8::from_str_radix(&value[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

/// Incus' REST API, as far as the app uses it here.
async fn incus_api(
    State(fake): State<Arc<Fake>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let parts: Vec<&str> = uri.path().trim_start_matches('/').split('/').collect();
    let instance = |name: &str| fake.instance(name);
    match (method, parts.as_slice()) {
        (Method::GET, ["1.0", "instances"]) => sync(json!(*fake.instances.lock().unwrap())),
        (Method::GET, ["1.0", "instances", name]) => match instance(name) {
            Some(instance) => sync(instance),
            None => error(404, "Instance not found"),
        },
        (Method::GET, ["1.0", "instances", name, "state"]) => match instance(name) {
            Some(instance) => sync(instance["state"].clone()),
            None => error(404, "Instance not found"),
        },
        // Making a VM goes on until the test ends, unless `make_done`.
        (Method::POST, ["1.0", "instances"]) => {
            let made: Value = serde_json::from_slice(&body).unwrap();
            fake.made.lock().unwrap().push(made.clone());
            if fake.make_done.load(Ordering::SeqCst) {
                let mut instance = vm(made["name"].as_str().unwrap(), "Running", 3);
                instance["type"] = made["type"].clone();
                instance["config"] = made["config"].clone();
                instance["expanded_devices"] = made["devices"].clone();
                fake.instances.lock().unwrap().push(instance);
            }
            axum::Json(json!({
                "type": "async", "operation": "/1.0/operations/make", "metadata": {},
            }))
            .into_response()
        }
        (Method::DELETE, ["1.0", "instances", name]) if instance(name).is_some() => {
            fake.instances
                .lock()
                .unwrap()
                .retain(|i| i["name"] != *name);
            sync(json!({}))
        }
        (Method::PATCH, ["1.0", "instances", name]) if instance(name).is_some() => {
            let body: Value = serde_json::from_slice(&body).unwrap();
            fake.patched
                .lock()
                .unwrap()
                .push(((*name).to_owned(), body.clone()));
            let mut instances = fake.instances.lock().unwrap();
            let instance = instances.iter_mut().find(|i| i["name"] == *name).unwrap();
            for (key, value) in body["config"].as_object().into_iter().flatten() {
                instance["config"][key] = value.clone();
            }
            sync(json!({}))
        }
        (Method::POST, ["1.0", "instances", name, "exec"]) if instance(name).is_some() => {
            let body = serde_json::from_slice(&body).unwrap();
            fake.execs.lock().unwrap().push(((*name).to_owned(), body));
            axum::Json(json!({
                "type": "async", "operation": "/1.0/operations/exec", "metadata": {},
            }))
            .into_response()
        }
        (Method::GET, ["1.0", "operations", "exec", "wait"]) => loop {
            if let Some(code) = *fake.exec_return.lock().unwrap() {
                break sync(json!({ "status": "Success", "metadata": { "return": code } }));
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        },
        // As this package sets it up.
        (Method::GET, ["1.0", "storage-pools", "default"]) => {
            sync(json!({ "name": "default", "driver": "dir" }))
        }
        (Method::GET, ["1.0", "operations", "make"]) => {
            if fake.make_done.load(Ordering::SeqCst) {
                sync(json!({ "status": "Success" }))
            } else {
                sync(json!({ "status": "Running" }))
            }
        }
        (Method::PUT, ["1.0", "instances", _, "state"]) => error(500, "should not be called"),
        (Method::GET, ["1.0", "instances", "dev", "snapshots"]) => sync(json!([
            { "name": "dev/old", "created_at": "2026-11-01T00:00:00Z" },
            { "name": "dev/new", "created_at": "2026-11-15T00:00:00Z" },
        ])),
        (method, ["1.0", "instances", _, "files"]) => {
            let path = decode(uri.query().unwrap().strip_prefix("path=").unwrap());
            if method == Method::GET {
                read(&fake, &path)
            } else {
                write(&fake, &path, &headers, body)
            }
        }
        _ => error(404, "not found"),
    }
}

fn read(fake: &Fake, path: &str) -> Response {
    match fake.node(path) {
        Some(Node::File {
            content,
            uid,
            gid,
            mode,
        }) => (
            [
                ("x-incus-type", "file".to_owned()),
                ("x-incus-uid", uid.to_string()),
                ("x-incus-gid", gid.to_string()),
                ("x-incus-mode", format!("{mode:04o}")),
                ("content-type", "application/octet-stream".to_owned()),
            ],
            content,
        )
            .into_response(),
        Some(Node::Link(target)) => (
            [
                ("x-incus-type", "symlink"),
                ("content-type", "application/octet-stream"),
            ],
            target,
        )
            .into_response(),
        Some(Node::Dir) => {
            let prefix = format!("{}/", path.trim_end_matches('/'));
            let entries: Vec<String> = fake
                .files
                .lock()
                .unwrap()
                .keys()
                .filter_map(|key| key.strip_prefix(&prefix))
                .filter(|rest| !rest.is_empty() && !rest.contains('/'))
                .map(str::to_owned)
                .collect();
            let mut response = sync(json!(entries));
            response
                .headers_mut()
                .insert("x-incus-type", "directory".parse().unwrap());
            response
        }
        None => error(404, "Not found"),
    }
}

fn write(fake: &Fake, path: &str, headers: &HeaderMap, body: Bytes) -> Response {
    let header = |name: &str| headers.get(name).unwrap().to_str().unwrap().to_owned();
    let parent = std::path::Path::new(path)
        .parent()
        .unwrap()
        .to_str()
        .unwrap();
    if fake.node(parent) != Some(Node::Dir) {
        return error(404, "Parent directory not found");
    }
    let node = match header("x-incus-type").as_str() {
        "directory" => Node::Dir,
        _ => Node::File {
            content: body.to_vec(),
            uid: header("x-incus-uid").parse().unwrap(),
            gid: header("x-incus-gid").parse().unwrap(),
            mode: u32::from_str_radix(&header("x-incus-mode"), 8).unwrap(),
        },
    };
    fake.files.lock().unwrap().insert(path.to_owned(), node);
    sync(json!({}))
}

/// The app with a fake Incus behind it, and the fake (to see what was written).
struct Test {
    app: Router,
    fake: Arc<Fake>,
    socket: PathBuf,
}

impl Drop for Test {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.socket);
    }
}

fn socket_path() -> PathBuf {
    std::env::temp_dir().join(format!(
        "environment-incus-{}.sock",
        uuid::Uuid::new_v4().simple()
    ))
}

fn state_with(socket: PathBuf, core: names::Core) -> AppState {
    AppState {
        incus: incus::Incus::new(socket),
        vms: Arc::new(vms::Vms::new(std::env::temp_dir())),
        shells: Arc::default(),
        core,
    }
}

fn app_with(socket: PathBuf, core: names::Core) -> Router {
    crate::app(state_with(socket, core), None)
}

/// The environment core's name check, done as the core does it: by listing the providers, this
/// one included. `other` is taken by another provider.
async fn fake_core(provider: Arc<OnceLock<Router>>) -> names::Core {
    async fn check(
        State(provider): State<Arc<OnceLock<Router>>>,
        Path(name): Path<String>,
    ) -> axum::Json<Value> {
        let (_, list) = call(
            provider.get().unwrap(),
            Who::Core,
            Method::GET,
            ENVIRONMENTS_PATH,
            None,
        )
        .await;
        let here = list["environments"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["name"] == name);
        axum::Json(match (here, name.as_str()) {
            (true, _) => json!({ "name": name, "available": false, "owner": "environment-incus",
                "error": format!("{name} is taken: Incus has an environment with that name") }),
            (false, "other") => json!({ "name": name, "available": false, "owner": "elsewhere",
                "error": "other is taken: Elsewhere has an environment with that name" }),
            (false, _) => json!({ "name": name, "available": true }),
        })
    }
    let core = Router::new()
        .route(
            "/api/packages",
            get(|| async { axum::Json(json!([{ "name": "environment" }])) }),
        )
        .route(
            &format!("/pkg/environment{NAMES_PATH}/{{name}}"),
            get(check),
        )
        .with_state(provider);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, core).await.unwrap() });
    names::Core::at(url)
}

async fn test() -> Test {
    let fake = Arc::new(Fake::new());
    let socket = socket_path();
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    let incus = Router::new()
        .fallback(incus_api)
        .with_state(Arc::clone(&fake));
    tokio::spawn(async move { axum::serve(listener, incus).await.unwrap() });
    Test {
        app: app_with(socket.clone(), names::Core::none()),
        fake,
        socket,
    }
}

#[derive(Clone, Copy)]
enum Who {
    /// The environment core.
    Core,
    User,
    Nobody,
}

async fn call(
    app: &Router,
    who: Who,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut request = Request::builder().method(method).uri(path);
    request = match who {
        Who::Core => request.header("x-brxsys-source-pkg", "environment"),
        Who::User => request.header("x-brxsys-user", "1"),
        Who::Nobody => request,
    };
    let request = match body {
        Some(body) => request
            .header("content-type", "application/json")
            .body(Body::from(body.to_string())),
        None => request.body(Body::empty()),
    }
    .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let body = serde_json::from_slice(&body)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&body).into_owned()));
    (status, body)
}

async fn core(app: &Router, path: &str, body: Value) -> (StatusCode, Value) {
    call(app, Who::Core, Method::POST, path, Some(body)).await
}

fn error_of(body: &Value) -> &str {
    body["error"].as_str().unwrap_or_default()
}

#[tokio::test]
async fn the_provider_api_is_for_packages_and_the_pages_api_for_users() {
    let test = test().await;
    for who in [Who::User, Who::Nobody] {
        let (status, body) = call(&test.app, who, Method::GET, ENVIRONMENTS_PATH, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert!(!error_of(&body).is_empty());
    }
    let (status, _) = call(&test.app, Who::Core, Method::GET, "/api/vms", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(&test.app, Who::User, Method::GET, "/api/vms", None).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn lists_the_vms_for_the_core() {
    let test = test().await;
    let (status, body) = call(&test.app, Who::Core, Method::GET, ENVIRONMENTS_PATH, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let list: EnvironmentList = serde_json::from_value(body).unwrap();
    assert_eq!(list.name, "Incus");
    assert_eq!(list.create_url.as_deref(), Some("/create"));
    let names: Vec<&str> = list.environments.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["boot", "box", "dev", "off"]);

    let dev = &list.environments[2];
    assert_eq!(dev.status, Status::Running);
    assert!(dev.ready);
    assert_eq!(dev.reason, None);
    assert_eq!(
        dev.details,
        [
            "Virtual machine",
            "Debian 13",
            "2 CPUs",
            "4 GB memory",
            "10 GB disk",
            "10.0.0.5"
        ]
    );
    assert_eq!(dev.detail_url, "/environments/dev");
    assert_eq!(
        dev.screen_url.as_deref(),
        Some("/environments/dev/screen-only")
    );
    assert_eq!(
        dev.capabilities,
        Capabilities {
            terminal: true,
            desktop: true,
            create_delete: true,
            start_stop: true,
            snapshots: true,
            resources: true,
        }
    );

    let boot = &list.environments[0];
    assert_eq!(boot.status, Status::Running);
    assert!(!boot.ready);
    assert!(boot.reason.as_deref().unwrap().contains("booting"));
    let off = &list.environments[3];
    assert_eq!(off.status, Status::Stopped);
    assert!(!off.ready);

    // A container: no desktop, and a disk it isn't kept to isn't shown.
    let container = &list.environments[1];
    assert_eq!(container.status, Status::Running);
    assert!(container.ready);
    assert_eq!(
        container.details,
        [
            "Container",
            "Debian 13",
            "2 CPUs",
            "4 GB memory",
            "10.0.0.5"
        ]
    );
    assert_eq!(
        container.capabilities,
        Capabilities {
            desktop: false,
            ..dev.capabilities
        }
    );
    // Without a screen, no screen page.
    assert_eq!(container.screen_url, None);
}

#[tokio::test]
async fn without_incus_the_list_says_why() {
    let app = app_with(socket_path(), names::Core::none());
    let (status, body) = call(&app, Who::Core, Method::GET, ENVIRONMENTS_PATH, None).await;
    assert!(status.is_server_error(), "{status}");
    assert!(error_of(&body).contains("Incus isn't running"), "{body}");
}

#[tokio::test]
async fn reads_files_directories_and_links() {
    let test = test().await;
    let read = |path: &str, max: u64| {
        core(
            &test.app,
            FILE_READ_PATH,
            json!({ "environment": "dev", "path": path, "max_bytes": max }),
        )
    };
    let hello = STANDARD.encode("hello");
    assert_eq!(
        read("/etc/motd", 100).await,
        (StatusCode::OK, json!({ "type": "file", "content": hello }))
    );
    assert_eq!(
        read("/etc/motd", 2).await,
        (StatusCode::OK, json!({ "type": "too_big", "size": 5 }))
    );
    // Links are followed; one to nothing says where it points.
    assert_eq!(
        read("/etc/link", 100).await,
        (StatusCode::OK, json!({ "type": "file", "content": hello }))
    );
    assert_eq!(
        read("/etc/dangling", 100).await,
        (
            StatusCode::OK,
            json!({ "type": "symlink", "target": "/nope" })
        )
    );
    assert_eq!(
        read("/nothing", 100).await,
        (StatusCode::OK, json!({ "type": "missing" }))
    );
    let (status, body) = read("/etc", 100).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["type"], "directory");
    let mut entries: Vec<&str> = body["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e.as_str().unwrap())
        .collect();
    entries.sort_unstable();
    assert_eq!(entries, ["dangling", "link", "motd"]);

    let (status, body) = read("etc/motd", 100).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}

#[tokio::test]
async fn files_need_a_vm_that_is_here_and_ready() {
    let test = test().await;
    let read = |environment: &str| {
        core(
            &test.app,
            FILE_READ_PATH,
            json!({ "environment": environment, "path": "/etc/motd", "max_bytes": 100 }),
        )
    };
    for missing in ["ghost", "Not-A-Name"] {
        let (status, body) = read(missing).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{missing}: {body}");
        assert!(error_of(&body).contains(missing));
    }
    let (status, body) = read("off").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error_of(&body), "off isn't ready: it's stopped");
    let (status, body) = read("boot").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(error_of(&body).contains("still booting"), "{body}");
}

#[tokio::test]
async fn writes_files_keeping_their_owner_or_making_them() {
    let test = test().await;
    let write = |path: &str, content: &[u8]| {
        core(
            &test.app,
            FILE_WRITE_PATH,
            json!({ "environment": "dev", "path": path, "content": STANDARD.encode(content) }),
        )
    };
    assert_eq!(write("/etc/motd", b"new").await.0, StatusCode::NO_CONTENT);
    assert_eq!(test.fake.node("/etc/motd"), Some(file(b"new", 1000, 0o600)));
    // Through a link, to where it points.
    assert_eq!(write("/etc/link", b"via").await.0, StatusCode::NO_CONTENT);
    assert_eq!(test.fake.node("/etc/motd"), Some(file(b"via", 1000, 0o600)));
    assert_eq!(test.fake.node("/etc/link"), Some(Node::Link("motd".into())));
    // A new one, with its directories.
    assert_eq!(
        write("/srv/app/x.txt", b"x").await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(test.fake.node("/srv"), Some(Node::Dir));
    assert_eq!(test.fake.node("/srv/app"), Some(Node::Dir));
    assert_eq!(test.fake.node("/srv/app/x.txt"), Some(file(b"x", 0, 0o644)));

    let (status, body) = write("/etc", b"x").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(error_of(&body), "/etc is a directory");
    // Bodies over axum's default 2 MB get through to the size check, not a 413.
    let too_big = vec![b'a'; MAX_FILE_BYTES as usize + 1];
    let (status, body) = write("/big", &too_big).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(error_of(&body).contains("more than"));
}

#[tokio::test]
async fn shells_say_what_is_wrong() {
    let test = test().await;
    let target = |environment: &str, shell: &str| json!({ "environment": environment, "session": "s1", "shell": shell });
    let with = |mut target: Value, extra: Value| {
        target
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        target
    };
    let run = |environment: &str, shell: &str| {
        core(
            &test.app,
            SHELL_RUN_PATH,
            with(
                target(environment, shell),
                json!({ "command": "ls", "timeout_secs": 1 }),
            ),
        )
    };
    let (status, body) = run("off", "main").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(error_of(&body).contains("isn't ready"), "{body}");
    assert_eq!(run("ghost", "main").await.0, StatusCode::NOT_FOUND);
    assert_eq!(run("dev", "a b").await.0, StatusCode::BAD_REQUEST);

    let wait = |environment: &str| {
        core(
            &test.app,
            SHELL_WAIT_PATH,
            with(target(environment, "main"), json!({ "timeout_secs": 1 })),
        )
    };
    let (status, body) = wait("dev").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(
        error_of(&body).contains("there's no shell \"main\" in dev"),
        "{body}"
    );
    assert_eq!(wait("ghost").await.0, StatusCode::NOT_FOUND);

    let (status, _) = core(
        &test.app,
        SHELL_SEND_PATH,
        with(target("dev", "main"), json!({ "timeout_secs": 1 })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        core(
            &test.app,
            SHELL_LIST_PATH,
            json!({ "environment": "dev", "session": "s1" })
        )
        .await,
        (StatusCode::OK, json!([]))
    );
}

#[tokio::test]
async fn create_checks_before_making_anything() {
    let test = test().await;
    let create = |name: &str, kind: &str| {
        call(
            &test.app,
            Who::User,
            Method::POST,
            "/api/vms",
            Some(json!({
                "name": name, "type": kind, "image": "debian-13",
                "cpus": 2, "memory_gib": 4, "disk_gib": 20,
            })),
        )
    };
    let make = |body: Value| call(&test.app, Who::User, Method::POST, "/api/vms", Some(body));
    assert_eq!(
        create("new", "lxc").await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    // The desktop image has no container build.
    let (status, body) = make(json!({
        "name": "new", "type": "container", "image": "ubuntu-26.04-desktop",
        "cpus": 2, "memory_gib": 4,
    }))
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        error_of(&body).contains("only for virtual machines"),
        "{body}"
    );
    // The dir pool wouldn't keep a container to a disk size: it isn't taken.
    let (status, body) = create("new", "container").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        error_of(&body).contains("can't limit a container's disk"),
        "{body}"
    );
    // A VM needs one.
    let (status, body) = make(json!({
        "name": "new", "image": "debian-13", "cpus": 2, "memory_gib": 4,
    }))
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(test.fake.made.lock().unwrap().is_empty());
    let (status, body) = create("Bad", "virtual-machine").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    // Taken by any instance, containers included.
    for taken in ["dev", "box"] {
        let (status, body) = create(taken, "virtual-machine").await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(
            error_of(&body),
            format!("there's already an environment called {taken}")
        );
    }
}

#[tokio::test]
async fn makes_vms_and_containers_that_run_docker() {
    let test = test().await;
    let make = |body: Value| call(&test.app, Who::User, Method::POST, "/api/vms", Some(body));
    let (status, body) = make(json!({
        "name": "vm1", "image": "debian-13", "cpus": 2, "memory_gib": 4, "disk_gib": 20,
    }))
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    let (status, body) = make(json!({
        "name": "box1", "type": "container", "image": "ubuntu-26.04", "cpus": 1, "memory_gib": 2,
    }))
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");

    let made = test.fake.made.lock().unwrap().clone();
    let [vm, container] = made.as_slice() else {
        panic!("{made:?}");
    };
    assert_eq!(vm["type"], "virtual-machine");
    assert!(
        vm["config"]["raw.qemu"]
            .as_str()
            .unwrap()
            .starts_with("-vnc unix:")
    );
    assert_eq!(vm["devices"]["root"]["size"], "20GiB");
    assert_eq!(vm["config"].get("security.nesting"), None);

    assert_eq!(container["type"], "container");
    assert_eq!(container["source"]["alias"], "ubuntu/26.04");
    assert_eq!(
        container["config"],
        json!({
            "limits.cpu": "1",
            "limits.memory": "2GiB",
            "user.environment.image": "ubuntu-26.04",
            "security.nesting": "true",
            "security.syscalls.intercept.mknod": "true",
            "security.syscalls.intercept.setxattr": "true",
        })
    );
    assert_eq!(container.get("devices"), None);

    // Both show as being made, with their type.
    let (_, list) = call(&test.app, Who::User, Method::GET, "/api/vms", None).await;
    let kind = |name: &str| {
        list.as_array()
            .unwrap()
            .iter()
            .find(|vm| vm["name"] == name)
            .map(|vm| (vm["type"].clone(), vm["status"].clone(), vm["disk"].clone()))
            .unwrap()
    };
    assert_eq!(
        kind("vm1"),
        (
            json!("virtual-machine"),
            json!("creating"),
            json!(20u64 << 30)
        )
    );
    assert_eq!(
        kind("box1"),
        (json!("container"), json!("creating"), Value::Null)
    );
    assert_eq!(kind("box").0, "container");
}

#[tokio::test]
async fn offers_the_types_the_pool_can_make() {
    let test = test().await;
    let (status, body) = call(&test.app, Who::User, Method::GET, "/api/types", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body,
        json!([
            { "id": "virtual-machine", "name": "Virtual machine", "desktop": true, "disk_size": true },
            { "id": "container", "name": "Container", "desktop": true, "disk_size": false },
        ])
    );
    let (_, images) = call(&test.app, Who::User, Method::GET, "/api/images", None).await;
    assert_eq!(images[0]["types"], json!(["virtual-machine", "container"]));
    assert_eq!(images[2]["types"], json!(["virtual-machine"]));
    assert_eq!(images[3]["id"], "debian-13-desktop");
    assert_eq!(images[3]["types"], json!(["container"]));
    assert!(images[3]["note"].as_str().unwrap().contains("Chromium"));
}

/// The environment as the pages' API shows it.
async fn vm_of(app: &Router, name: &str) -> Value {
    let (status, body) = call(
        app,
        Who::User,
        Method::GET,
        &format!("/api/vms/{name}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

/// Waits (up to 5 s) for the environment to be so.
async fn until(app: &Router, name: &str, done: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..500 {
        let vm = vm_of(app, name).await;
        if done(&vm) {
            return vm;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("{name} didn't get there: {}", vm_of(app, name).await);
}

/// The environment as the core lists it.
async fn listed(app: &Router, name: &str) -> brxsys_environment_provider_api::Environment {
    let (_, body) = call(app, Who::Core, Method::GET, ENVIRONMENTS_PATH, None).await;
    let list: EnvironmentList = serde_json::from_value(body).unwrap();
    list.environments
        .into_iter()
        .find(|e| e.name == name)
        .unwrap()
}

const INSTALLING: &str = "Installing the desktop…";

#[tokio::test]
async fn desktop_containers_are_made_with_a_screen() {
    let test = test().await;
    let make = |body: Value| call(&test.app, Who::User, Method::POST, "/api/vms", Some(body));
    let (status, body) = make(json!({
        "name": "desk", "image": "debian-13-desktop", "cpus": 2, "memory_gib": 4, "disk_gib": 20,
    }))
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(error_of(&body).contains("only for containers"), "{body}");

    let (status, body) = make(json!({
        "name": "desk", "type": "container", "image": "debian-13-desktop",
        "cpus": 2, "memory_gib": 4,
    }))
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    let made = test.fake.made.lock().unwrap().clone();
    let [container] = made.as_slice() else {
        panic!("{made:?}");
    };
    // The plain Debian image, as a container that runs Docker, with its desktop still to set up.
    assert_eq!(container["source"]["alias"], "debian/13");
    assert_eq!(
        container["config"],
        json!({
            "limits.cpu": "2",
            "limits.memory": "4GiB",
            "user.environment.image": "debian-13-desktop",
            "user.environment.desktop": "setup",
            "security.nesting": "true",
            "security.syscalls.intercept.mknod": "true",
            "security.syscalls.intercept.setxattr": "true",
        })
    );
    // Its VNC comes out where a VM's screen is.
    let socket = std::env::temp_dir().join("desk.sock");
    assert_eq!(
        container["devices"],
        json!({
            "desktop-vnc": {
                "type": "proxy",
                "listen": format!("unix:{}", socket.display()),
                "connect": "unix:/run/desktop/vnc.sock",
                "bind": "host",
                "mode": "0660",
            },
        })
    );

    let vm = vm_of(&test.app, "desk").await;
    assert_eq!(vm["status"], "creating");
    assert_eq!(vm["desktop"], true);
    assert_eq!(vm_of(&test.app, "box").await["desktop"], false);
    assert_eq!(vm_of(&test.app, "dev").await["desktop"], true);
    let desk = listed(&test.app, "desk").await;
    assert_eq!(desk.status, Status::Creating);
    assert!(desk.capabilities.desktop);
    // Its screen page says it's still being made until it's done.
    assert_eq!(
        desk.screen_url.as_deref(),
        Some("/environments/desk/screen-only")
    );
    assert!(!listed(&test.app, "box").await.capabilities.desktop);
}

#[tokio::test]
async fn sets_up_the_desktop_once_the_container_is_made() {
    let test = test().await;
    test.fake.make_done.store(true, Ordering::SeqCst);
    test.fake.add_setup_dirs();
    let (status, body) = call(
        &test.app,
        Who::User,
        Method::POST,
        "/api/vms",
        Some(json!({
            "name": "desk", "type": "container", "image": "debian-13-desktop",
            "cpus": 2, "memory_gib": 4,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");

    // Made, and its desktop being set up: it's still being made until that's done.
    let vm = until(&test.app, "desk", |_| {
        !test.fake.execs.lock().unwrap().is_empty()
    })
    .await;
    assert_eq!(vm["status"], "creating");
    assert_eq!(vm["progress"], INSTALLING);
    let desk = listed(&test.app, "desk").await;
    assert_eq!(desk.status, Status::Creating);
    assert!(!desk.ready);
    let (status, _) = call(&test.app, Who::User, Method::DELETE, "/api/vms/desk", None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let execs = test.fake.execs.lock().unwrap().clone();
    assert_eq!(execs[0].0, "desk");
    assert_eq!(
        execs[0].1["command"],
        json!(["/bin/bash", "/usr/local/sbin/brx-desktop-setup"])
    );
    let Some(Node::File {
        content, mode, uid, ..
    }) = test.fake.node("/usr/local/sbin/brx-desktop-setup")
    else {
        panic!("the setup script isn't there");
    };
    assert_eq!((mode, uid), (0o755, 0));
    let script = String::from_utf8(content).unwrap();
    assert!(script.starts_with("#!/bin/bash"));
    assert!(script.contains("-rfbunixpath /run/desktop/vnc.sock"));
    assert!(script.contains("-noreset"));
    // xfwm4's compositing keeps the screen one update behind on Xtigervnc: it's off by default.
    assert!(script.contains("/etc/xdg/xfce4/xfconf/xfce-perchannel-xml/xfwm4.xml"));
    assert!(script.contains(r#"<property name="use_compositing" type="bool" value="false"/>"#));

    *test.fake.exec_return.lock().unwrap() = Some(0);
    let vm = until(&test.app, "desk", |vm| vm["status"] != "creating").await;
    assert_eq!(vm["status"], "running", "{vm}");
    assert_eq!(vm["desktop"], true);
    assert_eq!(vm["progress"], Value::Null);
    assert!(test.fake.patched.lock().unwrap().contains(&(
        "desk".into(),
        json!({ "config": { "user.environment.desktop": "ready" } })
    )));
    let desk = listed(&test.app, "desk").await;
    assert_eq!(desk.status, Status::Running);
    assert!(desk.ready);
    assert!(desk.capabilities.desktop);
}

#[tokio::test]
async fn a_failed_desktop_setup_says_why_and_can_be_deleted() {
    let test = test().await;
    test.fake.make_done.store(true, Ordering::SeqCst);
    test.fake.add_setup_dirs();
    test.fake.files.lock().unwrap().insert(
        "/var/log/brx-desktop-setup.log".into(),
        file(
            format!(
                "Reading package lists...\n{}\nE: Unable to locate package chromium\n\n",
                "x".repeat(3000)
            )
            .as_bytes(),
            0,
            0o644,
        ),
    );
    *test.fake.exec_return.lock().unwrap() = Some(100);
    let (status, body) = call(
        &test.app,
        Who::User,
        Method::POST,
        "/api/vms",
        Some(json!({
            "name": "desk", "type": "container", "image": "debian-13-desktop",
            "cpus": 2, "memory_gib": 4,
        })),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    let vm = until(&test.app, "desk", |vm| vm["status"] == "failed").await;
    let error = vm["error"].as_str().unwrap();
    assert!(error.contains("exit code 100"), "{error}");
    assert!(
        error.contains("E: Unable to locate package chromium"),
        "{error}"
    );
    // Only the end of a long log line.
    assert!(error.chars().count() < 500, "{error}");
    assert_eq!(vm["progress"], Value::Null);
    let desk = listed(&test.app, "desk").await;
    assert_eq!(desk.status, Status::Error);
    assert!(desk.reason.unwrap().contains("Unable to locate package"));
    // It's never marked as set up.
    assert!(test.fake.patched.lock().unwrap().is_empty());

    // Deleting it deletes what Incus has of it (off already here: the fake doesn't stop things).
    for instance in test.fake.instances.lock().unwrap().iter_mut() {
        if instance["name"] == "desk" {
            instance["status"] = json!("Stopped");
        }
    }
    let (status, body) = call(&test.app, Who::User, Method::DELETE, "/api/vms/desk", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert!(test.fake.instance("desk").is_none());
}

#[tokio::test]
async fn finishes_an_unfinished_desktop_when_it_starts() {
    let test = test().await;
    test.fake.add_unfinished_desktop("desk");
    let state = state_with(test.socket.clone(), names::Core::none());
    let app = crate::app(state.clone(), None);

    // Before the package picks it up again, Incus' config says it isn't made.
    let vm = vm_of(&app, "desk").await;
    assert_eq!(vm["status"], "creating");
    assert_eq!(vm["progress"], INSTALLING);
    assert_eq!(vm["desktop"], true);
    assert!(listed(&app, "desk").await.capabilities.desktop);

    tokio::spawn(vms::resume_desktops(state));
    let vm = until(&app, "desk", |_| {
        !test.fake.execs.lock().unwrap().is_empty()
    })
    .await;
    assert_eq!(vm["status"], "creating");
    assert_eq!(vm["image"], "Debian 13 desktop");
    assert_eq!(vm["cpus"], 2);
    assert_eq!(test.fake.execs.lock().unwrap().len(), 1);

    *test.fake.exec_return.lock().unwrap() = Some(0);
    let vm = until(&app, "desk", |vm| vm["status"] != "creating").await;
    assert_eq!(vm["status"], "running", "{vm}");
    // Other containers are left alone.
    assert!(
        test.fake
            .execs
            .lock()
            .unwrap()
            .iter()
            .all(|(name, _)| name == "desk")
    );
}

#[tokio::test]
async fn a_running_container_changes_its_limits_but_not_its_disk() {
    let test = test().await;
    let resources = |body: Value| {
        call(
            &test.app,
            Who::User,
            Method::PUT,
            "/api/vms/box/resources",
            Some(body),
        )
    };
    let (status, body) = resources(json!({ "disk_gib": 50 })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let (status, body) = resources(json!({ "cpus": 4, "memory_gib": 8 })).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["type"], "container");
    assert_eq!(
        *test.fake.patched.lock().unwrap(),
        [(
            "box".to_owned(),
            json!({ "config": { "limits.cpu": "4", "limits.memory": "8GiB" } })
        )]
    );
}

#[tokio::test]
async fn create_asks_the_core_before_holding_the_name() {
    let test = test().await;
    let provider = Arc::new(OnceLock::new());
    let app = app_with(test.socket.clone(), fake_core(Arc::clone(&provider)).await);
    provider.set(app.clone()).unwrap();
    let create = |name: &'static str| {
        call(
            &app,
            Who::User,
            Method::POST,
            "/api/vms",
            Some(json!({
                "name": name, "image": "debian-13", "cpus": 1, "memory_gib": 1, "disk_gib": 5,
            })),
        )
    };
    // The core finds this provider's own pending VM in its listing: it mustn't be there yet.
    let (status, body) = create("fresh").await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    let (_, list) = call(&app, Who::User, Method::GET, "/api/vms", None).await;
    assert!(
        list.as_array()
            .unwrap()
            .iter()
            .any(|vm| vm["name"] == "fresh" && vm["status"] == "creating"),
        "{list}"
    );
    // Now it's there, so the same name again is refused.
    let (status, body) = create("fresh").await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    // Another provider's name.
    let (status, body) = create("other").await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(
        error_of(&body),
        "other is taken: Elsewhere has an environment with that name"
    );
}

#[tokio::test]
async fn start_and_stop_are_done_when_it_is_so_already() {
    let test = test().await;
    let act = async |name: &str, action: &str| {
        let path = format!("/api/vms/{name}/state");
        call(
            &test.app,
            Who::User,
            Method::PUT,
            &path,
            Some(json!({ "action": action })),
        )
        .await
    };
    // Without asking Incus, which answers these with an error.
    let (status, body) = act("dev", "start").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "running");
    let (status, body) = act("off", "stop").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "stopped");
    let (status, body) = act("off", "restart").await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
}

#[tokio::test]
async fn resources_are_checked_before_whether_it_is_off() {
    let test = test().await;
    let (status, body) = call(
        &test.app,
        Who::User,
        Method::PUT,
        "/api/vms/dev/resources",
        Some(json!({ "cpus": 0 })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let (status, body) = call(
        &test.app,
        Who::User,
        Method::PUT,
        "/api/vms/dev/resources",
        Some(json!({ "cpus": 2 })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
}

#[tokio::test]
async fn lists_snapshots_newest_first() {
    let test = test().await;
    let (status, body) = call(
        &test.app,
        Who::User,
        Method::GET,
        "/api/vms/dev/snapshots",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body,
        json!([
            { "name": "new", "created_at": "2026-11-15T00:00:00Z" },
            { "name": "old", "created_at": "2026-11-01T00:00:00Z" },
        ])
    );
    let (status, _) = call(
        &test.app,
        Who::User,
        Method::GET,
        "/api/vms/ghost/snapshots",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
