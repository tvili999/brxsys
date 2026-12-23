//! The environment provider API (`brxsys-environment-provider-api`, version 1): how the
//! environment core lists this package's machines, and runs the agent's shells and file tools on
//! them. Only packages call it (the core, with its package token); users use the pages' API under
//! `/api`. See the API crate's README for the contract.

use std::{sync::Arc, time::Duration};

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
use russh_sftp::{
    client::{SftpSession, error::Error as SftpError},
    protocol::{FileAttributes, OpenFlags, StatusCode as SftpStatus},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::{
    AppState,
    error::ApiError,
    machines::{Health, Machine},
    shells::Key,
    user::Package,
};

/// The provider's name on the core's pages.
const NAME: &str = "Remote machines";
/// The create iframe: the app's page at this path shows the form that adds a machine.
const CREATE_URL: &str = "/create";
/// How many links a file read or write follows.
const MAX_LINKS: usize = 8;

/// What every machine can do here: a terminal, besides shells and files. They're there already,
/// so they aren't made, deleted, started or stopped here.
const CAPABILITIES: Capabilities = Capabilities {
    terminal: true,
    desktop: false,
    create_delete: false,
    start_stop: false,
    snapshots: false,
    resources: false,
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

async fn list(_caller: Package, State(state): State<AppState>) -> Json<EnvironmentList> {
    Json(EnvironmentList {
        name: NAME.into(),
        create_url: Some(CREATE_URL.into()),
        environments: state
            .machines
            .list()
            .iter()
            .map(|machine| environment(machine))
            .collect(),
    })
}

/// A machine as the core lists it.
pub fn environment(machine: &Machine) -> Environment {
    let record = machine.record.lock().unwrap().clone();
    let (status, reason) = match machine.health() {
        Health::Connecting => (Status::Starting, Some("connecting to it".to_owned())),
        Health::Ready => (Status::Running, None),
        Health::Unavailable(why) => (Status::Unavailable, Some(why)),
        Health::HostKeyChanged { .. } => (
            Status::Unavailable,
            Some(
                "its host key changed: it isn't connected to until the new key is accepted on its \
                 page"
                    .to_owned(),
            ),
        ),
    };
    let mut details = vec![if record.port == 22 {
        format!("{}@{}", record.username, record.host)
    } else {
        format!("{}@{}:{}", record.username, record.host, record.port)
    }];
    details.extend(machine.info().and_then(|info| info.os));
    Environment {
        name: record.name.clone(),
        ready: matches!(status, Status::Running),
        status,
        reason,
        details,
        capabilities: CAPABILITIES,
        detail_url: detail_url(&record.name),
        screen_url: None,
    }
}

/// The machine, if it's here and can be used now.
fn ready(state: &AppState, name: &str) -> Result<Arc<Machine>, ApiError> {
    let machine = found(state, name)?;
    match machine.unready() {
        Some(why) => Err(ApiError::Conflict(why)),
        None => Ok(machine),
    }
}

fn found(state: &AppState, name: &str) -> Result<Arc<Machine>, ApiError> {
    valid_name(name)
        .then(|| state.machines.get(name))
        .flatten()
        .ok_or_else(|| ApiError::NoEnvironment(name.to_owned()))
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
    let machine = ready(&state, &key.environment)?;
    let report = state
        .shells
        .run(&machine, &key, &run.command, timeout(run.timeout_secs))
        .await
        .map_err(ApiError::Conflict)?;
    Ok(Json(report.into()))
}

/// A shell on a machine that isn't here is `404`, unlike one that isn't open.
fn known(state: &AppState, key: &Key) -> Result<(), ApiError> {
    if state.shells.has(key) {
        return Ok(());
    }
    found(state, &key.environment).map(|_| ())
}

async fn shell_wait(
    caller: Package,
    State(state): State<AppState>,
    Json(wait): Json<ShellWait>,
) -> Result<Json<ShellReport>, ApiError> {
    let key = key(&state, &caller, wait.target)?;
    known(&state, &key)?;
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
    known(&state, &key)?;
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
    known(&state, &key)?;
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

fn missing(err: &SftpError) -> bool {
    matches!(err, SftpError::Status(status) if status.status_code == SftpStatus::NoSuchFile)
}

fn sftp_failed(what: &str, path: &str, err: SftpError) -> ApiError {
    ApiError::Conflict(format!("couldn't {what} {path}: {err}"))
}

/// What's at a path.
enum Found {
    File {
        size: u64,
    },
    Directory,
    /// A link, with where it points.
    Link(String),
}

async fn stat(sftp: &SftpSession, path: &str) -> Result<Option<Found>, ApiError> {
    match sftp.symlink_metadata(path).await {
        Ok(meta) if meta.is_symlink() => {
            let target = sftp
                .read_link(path)
                .await
                .map_err(|err| sftp_failed("read the link", path, err))?;
            Ok(Some(Found::Link(target.to_string())))
        }
        Ok(meta) if meta.is_dir() => Ok(Some(Found::Directory)),
        Ok(meta) => Ok(Some(Found::File { size: meta.len() })),
        Err(err) if missing(&err) => Ok(None),
        Err(err) => Err(sftp_failed("look at", path, err)),
    }
}

/// What's at a path, following links: the entry and the path it was found at, or `None` when
/// nothing is there (also at the end of a link).
async fn lookup(sftp: &SftpSession, path: &str) -> Result<(Option<Found>, String), ApiError> {
    let mut path = path.to_owned();
    for _ in 0..=MAX_LINKS {
        match stat(sftp, &path).await? {
            Some(Found::Link(target)) => path = resolve(&path, &target),
            found => return Ok((found, path)),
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
    let machine = ready(&state, &read.environment)?;
    let path = absolute(&read.path)?;
    let max = read.max_bytes.min(MAX_FILE_BYTES);
    let sftp = machine.sftp().await.map_err(ApiError::Conflict)?;
    let sftp = &sftp.session;
    let (found, at) = lookup(sftp, path).await?;
    let entry = match found {
        Some(Found::File { size }) if size > max => Entry::TooBig { size },
        Some(Found::File { .. }) => {
            let mut file = sftp
                .open(at.as_str())
                .await
                .map_err(|err| sftp_failed("read", &at, err))?;
            // Read up to one byte more than allowed: a file that grew meanwhile is too big too.
            let mut content = Vec::new();
            (&mut file)
                .take(max + 1)
                .read_to_end(&mut content)
                .await
                .map_err(|err| ApiError::Conflict(format!("couldn't read {at}: {err}")))?;
            let _ = file.shutdown().await;
            if content.len() as u64 > max {
                Entry::TooBig {
                    size: content.len() as u64,
                }
            } else {
                Entry::File { content }
            }
        }
        Some(Found::Directory) => {
            let entries = sftp
                .read_dir(at.as_str())
                .await
                .map_err(|err| sftp_failed("list", &at, err))?
                .map(|entry| entry.file_name().to_string())
                .filter(|name| name != "." && name != "..")
                .collect();
            Entry::Directory { entries }
        }
        Some(Found::Link(target)) => Entry::Symlink { target },
        // A link to nothing: where it points.
        None if at != path => match stat(sftp, path).await? {
            Some(Found::Link(target)) => Entry::Symlink { target },
            _ => Entry::Missing,
        },
        None => Entry::Missing,
    };
    Ok(Json(entry))
}

async fn file_write(
    _caller: Package,
    State(state): State<AppState>,
    Json(write): Json<FileWrite>,
) -> Result<StatusCode, ApiError> {
    let machine = ready(&state, &write.environment)?;
    let path = absolute(&write.path)?;
    if path.ends_with('/') {
        return Err(ApiError::BadRequest(format!(
            "{path} ends with a slash: give the path of a file"
        )));
    }
    if write.content.len() as u64 > MAX_FILE_BYTES {
        return Err(ApiError::BadRequest(format!(
            "that's more than {MAX_FILE_BYTES} bytes"
        )));
    }
    let sftp = machine.sftp().await.map_err(ApiError::Conflict)?;
    let sftp = &sftp.session;
    let (found, at) = lookup(sftp, path).await?;
    let new = match found {
        Some(Found::File { .. }) => false,
        Some(Found::Directory) => {
            return Err(ApiError::BadRequest(format!("{path} is a directory")));
        }
        Some(Found::Link(_)) | None => {
            make_parents(sftp, &at).await?;
            true
        }
    };
    // An existing file is truncated, which keeps its owner and mode; a new one is root's (SFTP
    // runs as root), 0644 whatever the server's umask.
    let mut attributes = FileAttributes::empty();
    if new {
        attributes.permissions = Some(0o644);
    }
    let mut file = sftp
        .open_with_flags_and_attributes(
            at.as_str(),
            OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::WRITE,
            attributes.clone(),
        )
        .await
        .map_err(|err| sftp_failed("write", &at, err))?;
    file.write_all(&write.content)
        .await
        .map_err(|err| ApiError::Conflict(format!("couldn't write {at}: {err}")))?;
    file.shutdown()
        .await
        .map_err(|err| ApiError::Conflict(format!("couldn't write {at}: {err}")))?;
    if new {
        sftp.set_metadata(at.as_str(), attributes)
            .await
            .map_err(|err| sftp_failed("set the mode of", &at, err))?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Makes the directories a new file goes in that aren't there yet (root's, 0755).
async fn make_parents(sftp: &SftpSession, path: &str) -> Result<(), ApiError> {
    let parent = std::path::Path::new(path).parent();
    let mut missing: Vec<&str> = Vec::new();
    for dir in parent.into_iter().flat_map(std::path::Path::ancestors) {
        let Some(dir) = dir.to_str().filter(|dir| *dir != "/") else {
            break;
        };
        match sftp.metadata(dir).await {
            Ok(meta) if meta.is_dir() => break,
            Ok(_) => return Err(ApiError::BadRequest(format!("{dir} isn't a directory"))),
            Err(err) if self::missing(&err) => missing.push(dir),
            Err(err) => return Err(sftp_failed("look at", dir, err)),
        }
    }
    for dir in missing.into_iter().rev() {
        if let Err(err) = sftp.create_dir(dir).await {
            // Another write may have made it meanwhile: SFTP says only "failure" then.
            match sftp.metadata(dir).await {
                Ok(meta) if meta.is_dir() => continue,
                _ => return Err(sftp_failed("make the directory", dir, err)),
            }
        }
        let mut mode = FileAttributes::empty();
        mode.permissions = Some(0o755);
        sftp.set_metadata(dir, mode)
            .await
            .map_err(|err| sftp_failed("set the mode of", dir, err))?;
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
