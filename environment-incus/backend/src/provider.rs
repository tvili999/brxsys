//! The environment provider API (`brxsys-environment-provider-api`, version 1): how the
//! environment core lists this package's VMs and containers, and runs the agent's shells and file
//! tools in them.
//! Only packages call it (the core, with its package token); users use the pages' API under
//! `/api`. See the API crate's README for the contract.

use std::time::Duration;

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::StatusCode,
    routing::{get, post},
};
use brxsys_environment_provider_api::{
    Capabilities, ENVIRONMENTS_PATH, Entry, Environment, EnvironmentList, FILE_READ_PATH,
    FILE_WRITE_PATH, FileRead, FileWrite, MAX_BODY_BYTES, MAX_FILE_BYTES, MAX_SHELL_TIMEOUT_SECS,
    SHELL_CLOSE_PATH, SHELL_LIST_PATH, SHELL_RUN_PATH, SHELL_SEND_PATH, SHELL_WAIT_PATH,
    ShellClose, ShellInfo, ShellList, ShellReport, ShellRun, ShellSend, ShellStatus, ShellTarget,
    ShellWait, Status, valid_name, valid_shell_name,
};
use bytes::Bytes;

use crate::{
    AppState,
    error::ApiError,
    incus::{self, Owner},
    shells::Key,
    user::Package,
    vms::{self, InstanceType, VmView},
};

/// The provider's name on the core's pages.
const NAME: &str = "Incus";
/// The create iframe: the app's page at this path shows the create form.
const CREATE_URL: &str = "/create";
/// How long the list may take: the core gives up after `LIST_TIMEOUT_SECS`.
const LIST_TIMEOUT: Duration = Duration::from_secs(4);
/// How many links a file read or write follows.
const MAX_LINKS: usize = 8;

/// What every VM can do here.
const VM_CAPABILITIES: Capabilities = Capabilities {
    terminal: true,
    desktop: true,
    create_delete: true,
    start_stop: true,
    snapshots: true,
    resources: true,
};

/// What a container without a desktop can do here: all a VM can but show a screen. Those of a
/// desktop image have one too (`VmView::desktop`).
const CONTAINER_CAPABILITIES: Capabilities = Capabilities {
    desktop: false,
    ..VM_CAPABILITIES
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route(ENVIRONMENTS_PATH, get(list))
        .route(SHELL_RUN_PATH, post(shell_run))
        .route(SHELL_WAIT_PATH, post(shell_wait))
        .route(SHELL_SEND_PATH, post(shell_send))
        .route(SHELL_CLOSE_PATH, post(shell_close))
        .route(SHELL_LIST_PATH, post(shell_list))
        .route(FILE_READ_PATH, post(file_read))
        .route(FILE_WRITE_PATH, post(file_write))
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
}

/// The detail iframe of an environment: the app's page for it.
pub fn detail_url(name: &str) -> String {
    format!("/environments/{name}")
}

/// The page with only an environment's screen, for other packages to embed.
pub fn screen_url(name: &str) -> String {
    format!("/environments/{name}/screen-only")
}

async fn list(
    _caller: Package,
    State(state): State<AppState>,
) -> Result<Json<EnvironmentList>, ApiError> {
    let vms = tokio::time::timeout(LIST_TIMEOUT, vms::all(&state))
        .await
        .map_err(|_| {
            ApiError::Unavailable("Incus took too long to list the environments".into())
        })??;
    Ok(Json(EnvironmentList {
        name: NAME.into(),
        create_url: Some(CREATE_URL.into()),
        environments: vms.iter().map(environment).collect(),
    }))
}

/// A VM or container as the core lists it.
pub fn environment(vm: &VmView) -> Environment {
    let (status, reason) = match vm.status.as_str() {
        "creating" => (Status::Creating, vm.progress.clone()),
        "failed" => (
            Status::Error,
            Some(format!(
                "it couldn't be made: {}",
                vm.error.as_deref().unwrap_or("Incus didn't say why")
            )),
        ),
        "running" if !vm.agent => (
            Status::Running,
            Some("it's still booting: its agent isn't up yet".into()),
        ),
        "running" => (Status::Running, None),
        "starting" => (Status::Starting, None),
        "stopping" => (Status::Stopping, None),
        "stopped" => (Status::Stopped, None),
        "frozen" => (
            Status::Unavailable,
            Some("it's paused (frozen) in Incus".into()),
        ),
        "error" => (Status::Error, Some("Incus says it's broken".into())),
        other => (Status::Unknown, Some(format!("Incus says it's {other}"))),
    };
    let mut details: Vec<String> = vec![vm.kind.label().to_owned()];
    details.extend(vm.image.clone());
    details.extend(vm.cpus.map(|cpus| match cpus {
        1 => "1 CPU".to_owned(),
        cpus => format!("{cpus} CPUs"),
    }));
    details.extend(vm.memory.map(|memory| format!("{} memory", gib(memory))));
    details.extend(vm.disk.map(|disk| format!("{} disk", gib(disk))));
    details.extend(vm.addresses.iter().cloned());
    let capabilities = match vm.kind {
        InstanceType::VirtualMachine => VM_CAPABILITIES,
        InstanceType::Container => Capabilities {
            desktop: vm.desktop,
            ..CONTAINER_CAPABILITIES
        },
    };
    Environment {
        name: vm.name.clone(),
        status,
        reason,
        ready: vm.agent,
        details,
        capabilities,
        detail_url: detail_url(&vm.name),
        screen_url: capabilities.desktop.then(|| screen_url(&vm.name)),
    }
}

/// A size as the frontends show one (ui-kit's `formatBytes`): GB of 1024³ bytes, sizes being set
/// in whole GB.
fn gib(bytes: u64) -> String {
    const GIB: u64 = 1 << 30;
    if bytes.is_multiple_of(GIB) {
        format!("{} GB", bytes / GIB)
    } else {
        format!("{:.1} GB", bytes as f64 / GIB as f64)
    }
}

/// The VM is here and can run commands now; why not, if it can't.
async fn ready(state: &AppState, name: &str) -> Result<(), ApiError> {
    if !valid_name(name) {
        return Err(ApiError::NoEnvironment(name.to_owned()));
    }
    let vm = match vms::find(state, name).await {
        Ok(vm) => vm,
        Err(ApiError::NotFound) => return Err(ApiError::NoEnvironment(name.to_owned())),
        Err(err) => return Err(err),
    };
    if vm.agent {
        return Ok(());
    }
    let environment = environment(&vm);
    let why = match environment.reason {
        Some(reason) => format!(
            "{name} isn't ready ({}): {reason}",
            environment.status.as_str()
        ),
        None => format!("{name} isn't ready: it's {}", environment.status.as_str()),
    };
    Err(ApiError::Conflict(why))
}

/// The shell a call is about, kept per calling package and its session; the call counts as
/// activity in the session.
fn key(state: &AppState, Package(package): &Package, target: ShellTarget) -> Result<Key, ApiError> {
    if target.session.is_empty() {
        return Err(ApiError::BadRequest("the session is empty".into()));
    }
    if !valid_shell_name(&target.shell) {
        return Err(ApiError::BadRequest(
            "a shell's name is up to 32 letters, digits, - and _".into(),
        ));
    }
    let session = format!("{package}/{}", target.session);
    state.shells.touch(&session);
    Ok(Key {
        session,
        environment: target.environment,
        name: target.shell,
    })
}

fn timeout(secs: u64) -> Duration {
    Duration::from_secs(secs.min(MAX_SHELL_TIMEOUT_SECS))
}

async fn shell_run(
    caller: Package,
    State(state): State<AppState>,
    Json(run): Json<ShellRun>,
) -> Result<Json<ShellReport>, ApiError> {
    let key = key(&state, &caller, run.target)?;
    ready(&state, &key.environment).await?;
    let report = state
        .shells
        .run(&state.incus, &key, &run.command, timeout(run.timeout_secs))
        .await
        .map_err(ApiError::Conflict)?;
    Ok(Json(report.into()))
}

/// A shell in an environment that isn't here is `404`, unlike one that isn't open.
async fn known(state: &AppState, key: &Key) -> Result<(), ApiError> {
    if state.shells.has(key) {
        return Ok(());
    }
    let here = valid_name(&key.environment)
        && match vms::find(state, &key.environment).await {
            Ok(_) => true,
            Err(ApiError::NotFound) => false,
            Err(err) => return Err(err),
        };
    if here {
        Ok(())
    } else {
        Err(ApiError::NoEnvironment(key.environment.clone()))
    }
}

async fn shell_wait(
    caller: Package,
    State(state): State<AppState>,
    Json(wait): Json<ShellWait>,
) -> Result<Json<ShellReport>, ApiError> {
    let key = key(&state, &caller, wait.target)?;
    known(&state, &key).await?;
    let report = state
        .shells
        .wait(&key, timeout(wait.timeout_secs))
        .await
        .map_err(ApiError::Conflict)?;
    Ok(Json(report.into()))
}

async fn shell_send(
    caller: Package,
    State(state): State<AppState>,
    Json(send): Json<ShellSend>,
) -> Result<Json<ShellReport>, ApiError> {
    if send.text.is_empty() && !send.interrupt {
        return Err(ApiError::BadRequest(
            "give text to send, or interrupt".into(),
        ));
    }
    let key = key(&state, &caller, send.target)?;
    known(&state, &key).await?;
    let report = state
        .shells
        .send(&key, &send.text, send.interrupt, timeout(send.timeout_secs))
        .await
        .map_err(ApiError::Conflict)?;
    Ok(Json(report.into()))
}

async fn shell_close(
    caller: Package,
    State(state): State<AppState>,
    Json(close): Json<ShellClose>,
) -> Result<Json<ShellReport>, ApiError> {
    let key = key(&state, &caller, close.target)?;
    known(&state, &key).await?;
    state.shells.close(&key).await.map_err(ApiError::Conflict)?;
    Ok(Json(ShellReport {
        output: String::new(),
        status: ShellStatus::Ended {
            reason: "it was closed".into(),
        },
        replaced: None,
    }))
}

async fn shell_list(
    Package(package): Package,
    State(state): State<AppState>,
    Json(list): Json<ShellList>,
) -> Json<Vec<ShellInfo>> {
    let session = format!("{package}/{}", list.session);
    state.shells.touch(&session);
    Json(
        state
            .shells
            .list(&session, &list.environment)
            .into_iter()
            .map(|(name, running)| ShellInfo { name, running })
            .collect(),
    )
}

fn absolute(path: &str) -> Result<&str, ApiError> {
    if path.starts_with('/') && !path.contains('\0') {
        Ok(path)
    } else {
        Err(ApiError::BadRequest(format!(
            "{path:?} isn't an absolute path"
        )))
    }
}

/// Where a link at `path` pointing to `target` leads.
fn resolve(path: &str, target: &str) -> String {
    if target.starts_with('/') {
        return target.to_owned();
    }
    let parent = std::path::Path::new(path)
        .parent()
        .unwrap_or(std::path::Path::new("/"));
    let mut parts: Vec<&str> = Vec::new();
    for part in parent
        .to_str()
        .unwrap_or("/")
        .split('/')
        .chain(target.split('/'))
    {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    format!("/{}", parts.join("/"))
}

/// What's at a path, following links: the entry and the path it was found at, or `None` when
/// nothing is there (also at the end of a link).
async fn lookup(
    state: &AppState,
    environment: &str,
    path: &str,
    max: u64,
) -> Result<(Option<incus::Entry>, String), ApiError> {
    let mut path = path.to_owned();
    for _ in 0..=MAX_LINKS {
        match state.incus.read_file_up_to(environment, &path, max).await {
            Ok(incus::Entry::Symlink(target)) => path = resolve(&path, &target),
            Ok(entry) => return Ok((Some(entry), path)),
            Err(err) if err.status == 404 => return Ok((None, path)),
            Err(err) => return Err(ApiError::Incus(err)),
        }
    }
    Err(ApiError::BadRequest(format!(
        "{path} is behind more than {MAX_LINKS} links"
    )))
}

async fn file_read(
    _caller: Package,
    State(state): State<AppState>,
    Json(read): Json<FileRead>,
) -> Result<Json<Entry>, ApiError> {
    ready(&state, &read.environment).await?;
    let path = absolute(&read.path)?;
    let max = read.max_bytes.min(MAX_FILE_BYTES);
    let (found, at) = lookup(&state, &read.environment, path, max).await?;
    Ok(Json(match found {
        Some(incus::Entry::File { contents, .. }) => Entry::File {
            content: contents.to_vec(),
        },
        Some(incus::Entry::TooBig { size, .. }) => Entry::TooBig { size },
        Some(incus::Entry::Directory(entries)) => Entry::Directory { entries },
        // `lookup` follows links.
        Some(incus::Entry::Symlink(target)) => Entry::Symlink { target },
        // A link to nothing: where it points.
        None if at != path => match state
            .incus
            .read_file_up_to(&read.environment, path, 0)
            .await
        {
            Ok(incus::Entry::Symlink(target)) => Entry::Symlink { target },
            _ => Entry::Missing,
        },
        None => Entry::Missing,
    }))
}

async fn file_write(
    _caller: Package,
    State(state): State<AppState>,
    Json(write): Json<FileWrite>,
) -> Result<StatusCode, ApiError> {
    ready(&state, &write.environment).await?;
    let path = absolute(&write.path)?;
    if write.content.len() as u64 > MAX_FILE_BYTES {
        return Err(ApiError::BadRequest(format!(
            "that's more than {MAX_FILE_BYTES} bytes"
        )));
    }
    let vm = &write.environment;
    // Only its owner is needed, so a file isn't read (unless it's empty).
    let (found, at) = lookup(&state, vm, path, 0).await?;
    let owner = match found {
        Some(incus::Entry::File { owner, .. } | incus::Entry::TooBig { owner, .. }) => owner,
        Some(incus::Entry::Directory(_)) => {
            return Err(ApiError::BadRequest(format!("{path} is a directory")));
        }
        Some(incus::Entry::Symlink(_)) | None => {
            make_parents(&state, vm, &at).await?;
            Owner::ROOT
        }
    };
    state
        .incus
        .write_file(vm, &at, Bytes::from(write.content), owner)
        .await
        .map_err(|err| {
            ApiError::Incus(incus::Error {
                message: format!("couldn't write {at}: {}", err.message),
                ..err
            })
        })?;
    Ok(StatusCode::NO_CONTENT)
}

/// Makes the directories a new file goes in that aren't there yet (root's, 0755).
async fn make_parents(state: &AppState, vm: &str, path: &str) -> Result<(), ApiError> {
    let parent = std::path::Path::new(path).parent();
    let mut missing: Vec<&str> = Vec::new();
    for dir in parent.into_iter().flat_map(std::path::Path::ancestors) {
        let Some(dir) = dir.to_str().filter(|dir| *dir != "/") else {
            break;
        };
        match state.incus.read_file_up_to(vm, dir, 0).await {
            Ok(incus::Entry::Directory(_)) | Ok(incus::Entry::Symlink(_)) => break,
            Ok(_) => {
                return Err(ApiError::BadRequest(format!("{dir} isn't a directory")));
            }
            Err(err) if err.status == 404 => missing.push(dir),
            Err(err) => return Err(ApiError::Incus(err)),
        }
    }
    for dir in missing.into_iter().rev() {
        state.incus.make_dir(vm, dir).await.map_err(|err| {
            ApiError::Incus(incus::Error {
                message: format!("couldn't make the directory {dir}: {}", err.message),
                ..err
            })
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_links() {
        assert_eq!(resolve("/etc/a", "/usr/b"), "/usr/b");
        assert_eq!(resolve("/etc/a", "b"), "/etc/b");
        assert_eq!(resolve("/etc/x/a", "../b/./c"), "/etc/b/c");
        assert_eq!(resolve("/a", "../../b"), "/b");
    }
}
