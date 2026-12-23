//! A provider for tests: environments that live in memory, with a pretend shell and file system.
//! It implements the whole provider API (see `brxsys-environment-provider-api`), the two iframes
//! and a pretend screen page for environments with a desktop (`set_desktop`), so the core's tools
//! and pages can be tried against it end to end. The core's unit tests use it in-process;
//! `cargo run --example test-provider` serves it (see `main.rs`). Never shipped.
//!
//! The shell understands a few commands, one per line: `echo <text>`, `pwd`, `cd <dir>`,
//! `cat <file>`, `exit <code>`, `true`, `false`, `sleep <secs>` (runs until interrupted), `read`
//! (waits for a line of input and echoes it) and `env` (the variables every environment gets).
//! Anything else is "command not found" with 127.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, State},
    http::{HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
    routing::{delete, get, post},
};
use brxsys_environment_provider_api::{
    Capabilities, ENVIRONMENTS_PATH, Entry, Environment, EnvironmentList, FILE_READ_PATH,
    FILE_WRITE_PATH, FileRead, FileWrite, MAX_BODY_BYTES, MAX_SHELLS_PER_SESSION, NameCheck,
    SHELL_CLOSE_PATH, SHELL_LIST_PATH, SHELL_RUN_PATH, SHELL_SEND_PATH, SHELL_WAIT_PATH,
    ShellClose, ShellInfo, ShellList, ShellReport, ShellRun, ShellSend, ShellStatus, ShellTarget,
    ShellWait, Status, valid_name, valid_shell_name,
};
use serde::Deserialize;
use serde_json::json;

#[derive(Clone)]
pub struct TestProvider {
    name: String,
    inner: Arc<Mutex<Inner>>,
    /// The core's `NAMES_PATH` (its URL) and a token for it, to check new names with.
    core: Option<(String, String)>,
}

#[derive(Default)]
struct Inner {
    environments: BTreeMap<String, Env>,
    shells: HashMap<ShellTarget, Shell>,
    /// See [`TestProvider::set_slow`].
    slow: Option<Duration>,
}

struct Env {
    running: bool,
    /// Whether it has a (pretend) screen, with its screen page.
    desktop: bool,
    /// Files by absolute path; directories are the paths' parents, plus those in `dirs`.
    files: BTreeMap<String, Vec<u8>>,
    dirs: BTreeSet<String>,
}

impl Env {
    fn new() -> Self {
        let mut files = BTreeMap::new();
        files.insert("/etc/hostname".into(), b"test\n".to_vec());
        Self {
            running: true,
            desktop: false,
            files,
            dirs: ["/root".to_owned(), "/tmp".to_owned()].into(),
        }
    }

    fn is_dir(&self, path: &str) -> bool {
        path == "/"
            || self.dirs.contains(path)
            || self
                .files
                .keys()
                .chain(self.dirs.iter())
                .any(|other| other.starts_with(&format!("{path}/")))
    }

    fn entries(&self, path: &str) -> Vec<String> {
        let prefix = if path == "/" {
            "/".to_owned()
        } else {
            format!("{path}/")
        };
        let names: BTreeSet<String> = self
            .files
            .keys()
            .chain(self.dirs.iter())
            .filter_map(|other| other.strip_prefix(&prefix))
            .filter_map(|rest| rest.split('/').next())
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .collect();
        names.into_iter().collect()
    }
}

#[derive(Default)]
struct Shell {
    cwd: String,
    /// What runs: `sleep` or `read`.
    running: Option<&'static str>,
    output: String,
    exit: Option<i64>,
}

impl TestProvider {
    /// A provider called `name` with running environments called `environments`.
    pub fn new(name: &str, environments: &[&str]) -> Self {
        let provider = Self {
            name: name.into(),
            inner: Arc::default(),
            core: None,
        };
        for environment in environments {
            provider.add(environment);
        }
        provider
    }

    /// Checks new names with the core at `names_url` (its `NAMES_PATH`), with `token`.
    pub fn with_core(mut self, names_url: &str, token: &str) -> Self {
        self.core = Some((names_url.trim_end_matches('/').into(), token.into()));
        self
    }

    /// Why the core refuses `name`, if it does (or can't be asked).
    async fn name_taken(&self, name: &str) -> Option<String> {
        let (url, token) = self.core.as_ref()?;
        let check = async {
            reqwest::Client::new()
                .get(format!("{url}/{name}"))
                .bearer_auth(token)
                .send()
                .await?
                .error_for_status()?
                .json::<NameCheck>()
                .await
        };
        match check.await {
            Ok(check) if check.available => None,
            Ok(check) => Some(check.error.unwrap_or_else(|| format!("{name} is taken"))),
            Err(err) => Some(format!("couldn't check the name with the core: {err}")),
        }
    }

    pub fn add(&self, name: &str) {
        self.inner
            .lock()
            .unwrap()
            .environments
            .insert(name.into(), Env::new());
    }

    pub fn set_running(&self, name: &str, running: bool) {
        let mut inner = self.inner.lock().unwrap();
        if let Some(env) = inner.environments.get_mut(name) {
            env.running = running;
        }
        if !running {
            inner.shells.retain(|target, _| target.environment != name);
        }
    }

    /// Makes a shell's command start `start` after its call came, and a call that runs or waits
    /// for one wait until it ends (or the call's timeout), as a real shell's do; `None` for
    /// commands that start and answer at once.
    pub fn set_slow(&self, start: Option<Duration>) {
        self.inner.lock().unwrap().slow = start;
    }

    /// Gives it a screen (`capabilities.desktop`, with its `screen_url`), or takes it away.
    pub fn set_desktop(&self, name: &str, desktop: bool) {
        if let Some(env) = self.inner.lock().unwrap().environments.get_mut(name) {
            env.desktop = desktop;
        }
    }

    pub fn file(&self, environment: &str, path: &str) -> Option<Vec<u8>> {
        let inner = self.inner.lock().unwrap();
        inner
            .environments
            .get(environment)?
            .files
            .get(path)
            .cloned()
    }

    /// Puts a file with any bytes in an environment, e.g. an image, which `write_file`'s text
    /// can't carry.
    pub fn put_file(&self, environment: &str, path: &str, content: &[u8]) {
        let mut inner = self.inner.lock().unwrap();
        if let Some(env) = inner.environments.get_mut(environment) {
            env.files.insert(path.into(), content.to_vec());
        }
    }

    /// The provider API, and the iframes with the API they use (`api/`, for the signed-in user).
    pub fn router(self) -> Router {
        Router::new()
            .route(ENVIRONMENTS_PATH, get(list))
            .route(SHELL_RUN_PATH, post(shell_run))
            .route(SHELL_WAIT_PATH, post(shell_wait))
            .route(SHELL_SEND_PATH, post(shell_send))
            .route(SHELL_CLOSE_PATH, post(shell_close))
            .route(SHELL_LIST_PATH, post(shell_list))
            .route(FILE_READ_PATH, post(file_read))
            .route(FILE_WRITE_PATH, post(file_write))
            .route("/create", get(create_page))
            .route("/tokens.js", get(tokens_js))
            .route("/environments/{name}", get(detail_page))
            .route("/environments/{name}/screen-only", get(screen_page))
            .route("/api/environments", post(create))
            .route("/api/environments/{name}", delete(remove))
            .route("/api/environments/{name}/state", post(set_state))
            // A whole file's write is bigger than axum's default 2 MB.
            .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
            .with_state(self)
    }
}

type Answer<T> = Result<Json<T>, Refusal>;

/// A call refused, with why: `{ "error": "..." }`.
pub struct Refusal(StatusCode, String);

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

fn refuse(status: StatusCode, error: impl Into<String>) -> Refusal {
    Refusal(status, error.into())
}

/// The provider API is for packages (the core), the pages' API for the signed-in user.
fn package(headers: &HeaderMap) -> Result<(), Refusal> {
    match headers.get("x-brxsys-source-pkg") {
        Some(_) => Ok(()),
        None => Err(refuse(StatusCode::UNAUTHORIZED, "only packages call this")),
    }
}

fn user(headers: &HeaderMap) -> Result<(), Refusal> {
    match (
        headers.get("x-brxsys-user"),
        headers.get("x-brxsys-for-user"),
    ) {
        (Some(_), None) => Ok(()),
        _ => Err(refuse(
            StatusCode::UNAUTHORIZED,
            "a signed-in user is required",
        )),
    }
}

async fn list(State(provider): State<TestProvider>, headers: HeaderMap) -> Answer<EnvironmentList> {
    package(&headers)?;
    let inner = provider.inner.lock().unwrap();
    let environments = inner
        .environments
        .iter()
        .map(|(name, env)| Environment {
            name: name.clone(),
            status: if env.running {
                Status::Running
            } else {
                Status::Stopped
            },
            reason: None,
            ready: env.running,
            details: vec!["test".into(), format!("{} files", env.files.len())],
            capabilities: Capabilities {
                desktop: env.desktop,
                create_delete: true,
                start_stop: true,
                ..Capabilities::default()
            },
            detail_url: format!("/environments/{name}"),
            screen_url: env
                .desktop
                .then(|| format!("/environments/{name}/screen-only")),
        })
        .collect();
    Ok(Json(EnvironmentList {
        name: provider.name.clone(),
        create_url: Some("/create".into()),
        environments,
    }))
}

/// The environment, running.
fn running<'a>(inner: &'a mut Inner, name: &str) -> Result<&'a mut Env, Refusal> {
    match inner.environments.get_mut(name) {
        None => Err(refuse(
            StatusCode::NOT_FOUND,
            format!("there's no environment {name}"),
        )),
        Some(env) if !env.running => Err(refuse(
            StatusCode::CONFLICT,
            format!("{name} isn't running (stopped)"),
        )),
        Some(env) => Ok(env),
    }
}

fn report(shell: &mut Shell) -> ShellReport {
    let status = match (shell.running, shell.exit.take()) {
        (Some(_), _) => ShellStatus::Running,
        (None, Some(code)) => ShellStatus::Exited { code },
        (None, None) => ShellStatus::Idle,
    };
    ShellReport {
        output: std::mem::take(&mut shell.output),
        status,
        replaced: None,
    }
}

fn absolute(cwd: &str, path: &str) -> String {
    if path.starts_with('/') {
        path.trim_end_matches('/').to_owned()
    } else if cwd == "/" {
        format!("/{path}")
    } else {
        format!("{cwd}/{path}")
    }
}

fn execute(env: &Env, shell: &mut Shell, command: &str) {
    for line in command
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
    {
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        let rest = rest.trim();
        let code = match word {
            "echo" => {
                shell.output.push_str(&format!("{rest}\n"));
                0
            }
            "pwd" => {
                shell.output.push_str(&format!("{}\n", shell.cwd));
                0
            }
            "cd" => {
                let dir = absolute(&shell.cwd, rest);
                if env.is_dir(&dir) {
                    shell.cwd = if dir.is_empty() { "/".into() } else { dir };
                    0
                } else {
                    shell
                        .output
                        .push_str(&format!("cd: {rest}: No such file or directory\n"));
                    1
                }
            }
            "cat" => match env.files.get(&absolute(&shell.cwd, rest)) {
                Some(content) => {
                    shell.output.push_str(&String::from_utf8_lossy(content));
                    0
                }
                None => {
                    shell
                        .output
                        .push_str(&format!("cat: {rest}: No such file or directory\n"));
                    1
                }
            },
            "env" => {
                shell
                    .output
                    .push_str("BRX_URL=http://relay\nBRX_API_KEY=test\n");
                0
            }
            "true" => 0,
            "false" => 1,
            "exit" => rest.parse().unwrap_or(0),
            "sleep" => {
                shell.running = Some("sleep");
                return;
            }
            "read" => {
                shell.running = Some("read");
                return;
            }
            _ => {
                shell
                    .output
                    .push_str(&format!("bash: {word}: command not found\n"));
                127
            }
        };
        shell.exit = Some(code);
    }
}

async fn shell_run(
    State(provider): State<TestProvider>,
    headers: HeaderMap,
    Json(call): Json<ShellRun>,
) -> Answer<ShellReport> {
    package(&headers)?;
    if !valid_shell_name(&call.target.shell) {
        return Err(refuse(StatusCode::BAD_REQUEST, "invalid shell name"));
    }
    let slow = provider.inner.lock().unwrap().slow;
    if let Some(start) = slow {
        tokio::time::sleep(start).await;
    }
    {
        let mut guard = provider.inner.lock().unwrap();
        let inner = &mut *guard;
        running(inner, &call.target.environment)?;
        let Inner {
            environments,
            shells,
            ..
        } = inner;
        let env = &environments[&call.target.environment];
        let open = shells
            .keys()
            .filter(|target| target.session == call.target.session)
            .count();
        if !shells.contains_key(&call.target) && open >= MAX_SHELLS_PER_SESSION {
            return Err(refuse(StatusCode::CONFLICT, "too many shells: close one"));
        }
        let shell = shells.entry(call.target.clone()).or_insert_with(|| Shell {
            cwd: "/root".into(),
            ..Shell::default()
        });
        if shell.running.is_some() {
            return Err(refuse(
                StatusCode::CONFLICT,
                "a command is still running in this shell: wait for it, interrupt it, or use \
                 another shell",
            ));
        }
        shell.output.clear();
        shell.exit = None;
        execute(env, shell, &call.command);
        if slow.is_none() {
            return Ok(Json(report(shell)));
        }
    }
    Ok(Json(
        settle(&provider, &call.target, call.timeout_secs).await,
    ))
}

/// The shell's report once its command ended, or after `timeout_secs` (for a slow provider).
async fn settle(provider: &TestProvider, target: &ShellTarget, timeout_secs: u64) -> ShellReport {
    let started = Instant::now();
    loop {
        {
            let mut inner = provider.inner.lock().unwrap();
            let Some(shell) = inner.shells.get_mut(target) else {
                return ShellReport::default();
            };
            if shell.running.is_none() || started.elapsed() >= Duration::from_secs(timeout_secs) {
                return report(shell);
            }
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn open_shell<'a>(inner: &'a mut Inner, target: &ShellTarget) -> Result<&'a mut Shell, Refusal> {
    inner.shells.get_mut(target).ok_or_else(|| {
        refuse(
            StatusCode::NOT_FOUND,
            format!(
                "there's no shell {:?} open in {}",
                target.shell, target.environment
            ),
        )
    })
}

async fn shell_wait(
    State(provider): State<TestProvider>,
    headers: HeaderMap,
    Json(call): Json<ShellWait>,
) -> Answer<ShellReport> {
    package(&headers)?;
    {
        let mut inner = provider.inner.lock().unwrap();
        let slow = inner.slow.is_some();
        let shell = open_shell(&mut inner, &call.target)?;
        if !slow || shell.running.is_none() {
            return Ok(Json(report(shell)));
        }
    }
    Ok(Json(
        settle(&provider, &call.target, call.timeout_secs).await,
    ))
}

async fn shell_send(
    State(provider): State<TestProvider>,
    headers: HeaderMap,
    Json(call): Json<ShellSend>,
) -> Answer<ShellReport> {
    package(&headers)?;
    {
        let mut inner = provider.inner.lock().unwrap();
        let slow = inner.slow.is_some();
        let shell = open_shell(&mut inner, &call.target)?;
        if shell.running == Some("read") && call.text.ends_with('\n') {
            shell.output.push_str(&call.text);
            shell.running = None;
            shell.exit = Some(0);
        }
        if call.interrupt && shell.running.is_some() {
            shell.output.push_str("^C\n");
            shell.running = None;
            shell.exit = Some(130);
        }
        if !slow || shell.running.is_none() {
            return Ok(Json(report(shell)));
        }
    }
    Ok(Json(
        settle(&provider, &call.target, call.timeout_secs).await,
    ))
}

async fn shell_close(
    State(provider): State<TestProvider>,
    headers: HeaderMap,
    Json(call): Json<ShellClose>,
) -> Result<StatusCode, Refusal> {
    package(&headers)?;
    let mut inner = provider.inner.lock().unwrap();
    open_shell(&mut inner, &call.target)?;
    inner.shells.remove(&call.target);
    Ok(StatusCode::NO_CONTENT)
}

async fn shell_list(
    State(provider): State<TestProvider>,
    headers: HeaderMap,
    Json(call): Json<ShellList>,
) -> Answer<Vec<ShellInfo>> {
    package(&headers)?;
    let inner = provider.inner.lock().unwrap();
    let mut shells: Vec<_> = inner
        .shells
        .iter()
        .filter(|(target, _)| {
            target.session == call.session && target.environment == call.environment
        })
        .map(|(target, shell)| ShellInfo {
            name: target.shell.clone(),
            running: shell.running.is_some(),
        })
        .collect();
    shells.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(Json(shells))
}

async fn file_read(
    State(provider): State<TestProvider>,
    headers: HeaderMap,
    Json(call): Json<FileRead>,
) -> Answer<Entry> {
    package(&headers)?;
    let mut inner = provider.inner.lock().unwrap();
    let env = running(&mut inner, &call.environment)?;
    let path = absolute("/", &call.path);
    let path = if path.is_empty() {
        "/".to_owned()
    } else {
        path
    };
    Ok(Json(match env.files.get(&path) {
        Some(content) if content.len() as u64 > call.max_bytes => Entry::TooBig {
            size: content.len() as u64,
        },
        Some(content) => Entry::File {
            content: content.clone(),
        },
        None if env.is_dir(&path) => Entry::Directory {
            entries: env.entries(&path),
        },
        None => Entry::Missing,
    }))
}

async fn file_write(
    State(provider): State<TestProvider>,
    headers: HeaderMap,
    Json(call): Json<FileWrite>,
) -> Result<StatusCode, Refusal> {
    package(&headers)?;
    let mut inner = provider.inner.lock().unwrap();
    let env = running(&mut inner, &call.environment)?;
    let path = absolute("/", &call.path);
    if env.is_dir(&path) {
        return Err(refuse(
            StatusCode::CONFLICT,
            format!("{path} is a directory"),
        ));
    }
    env.files.insert(path, call.content);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Create {
    name: String,
}

async fn create(
    State(provider): State<TestProvider>,
    headers: HeaderMap,
    Json(create): Json<Create>,
) -> Result<StatusCode, Refusal> {
    user(&headers)?;
    let name = create.name.trim();
    if !valid_name(name) {
        return Err(refuse(
            StatusCode::BAD_REQUEST,
            "a name is lowercase letters, digits and dashes, starting with a letter",
        ));
    }
    if provider
        .inner
        .lock()
        .unwrap()
        .environments
        .contains_key(name)
    {
        return Err(refuse(
            StatusCode::CONFLICT,
            format!("{name} is there already"),
        ));
    }
    if let Some(error) = provider.name_taken(name).await {
        return Err(refuse(StatusCode::CONFLICT, error));
    }
    provider.add(name);
    Ok(StatusCode::CREATED)
}

async fn remove(
    State(provider): State<TestProvider>,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> Result<StatusCode, Refusal> {
    user(&headers)?;
    let mut inner = provider.inner.lock().unwrap();
    if inner.environments.remove(&name).is_none() {
        return Err(refuse(
            StatusCode::NOT_FOUND,
            format!("there's no environment {name}"),
        ));
    }
    inner.shells.retain(|target, _| target.environment != name);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct SetState {
    running: bool,
}

async fn set_state(
    State(provider): State<TestProvider>,
    headers: HeaderMap,
    Path(name): Path<String>,
    Json(state): Json<SetState>,
) -> Result<StatusCode, Refusal> {
    user(&headers)?;
    if !provider
        .inner
        .lock()
        .unwrap()
        .environments
        .contains_key(&name)
    {
        return Err(refuse(
            StatusCode::NOT_FOUND,
            format!("there's no environment {name}"),
        ));
    }
    provider.set_running(&name, state.running);
    Ok(StatusCode::NO_CONTENT)
}

async fn create_page() -> Html<&'static str> {
    Html(include_str!("create.html"))
}

async fn detail_page() -> Html<&'static str> {
    Html(include_str!("detail.html"))
}

async fn screen_page() -> Html<&'static str> {
    Html(include_str!("screen.html"))
}

async fn tokens_js() -> impl IntoResponse {
    (
        [("content-type", "text/javascript")],
        include_str!("tokens.js"),
    )
}
