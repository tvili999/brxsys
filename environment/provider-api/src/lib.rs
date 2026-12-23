//! The brxsys environment provider API: how the `environment` package (the core) talks to the
//! packages that provide environments. It's the core's interface; providers depend on this crate
//! and implement it. The README next to this crate is the guide to writing a provider, with the
//! messages between the provider's iframes and the core's page.
//!
//! A provider is a package (or a dev tunnel) with the label [`LABEL`] set to the API version it
//! speaks, [`VERSION`]. The core finds providers by that label, and calls them through the system's
//! proxy with its package token, at `/pkg/<provider>/` followed by the paths below. Calls come with
//! `X-Brxsys-Source-Pkg` naming the core, and no user.
//!
//! Version 1:
//! - `GET` [`ENVIRONMENTS_PATH`] returns an [`EnvironmentList`]: the provider's name, its create
//!   iframe, and its environments with their status, capabilities, detail iframe and (with a
//!   desktop) screen page. The core asks every few seconds, and on every page load of its list, so
//!   it should answer quickly (within [`LIST_TIMEOUT_SECS`]) from what the provider knows.
//! - Shells, `POST` with JSON: [`SHELL_RUN_PATH`] ([`ShellRun`]), [`SHELL_WAIT_PATH`]
//!   ([`ShellWait`]), [`SHELL_SEND_PATH`] ([`ShellSend`]) and [`SHELL_CLOSE_PATH`]
//!   ([`ShellClose`]) answer a [`ShellReport`]; [`SHELL_LIST_PATH`] ([`ShellList`]) answers a list
//!   of [`ShellInfo`].
//! - Files, `POST` with JSON: [`FILE_READ_PATH`] ([`FileRead`]) answers an [`Entry`];
//!   [`FILE_WRITE_PATH`] ([`FileWrite`]) answers `204 No Content` (or any 2xx).
//!
//! A call that fails answers an HTTP error with `{ "error": "..." }`, a sentence the core shows as
//! it is (to the model as the tool's error), e.g. `dev is still booting: try again in a few
//! seconds`. An environment the provider doesn't have is `404`.
//!
//! **What the core does and the provider doesn't:** it keeps the names unique across providers,
//! checks the tools' input, numbers lines and cuts long files for reading, does edits (a read,
//! the replacement, a write) and formats what the model sees. So every environment answers the
//! same, whatever its provider. **What the provider does:** it runs the shells and keeps them, per
//! the caller's session (opaque, from the core), and reads and writes the files.
//!
//! The core's own endpoint for providers: `GET` [`NAMES_PATH`]`/<name>` on the core (the package
//! with the label [`CORE_LABEL`]) answers a [`NameCheck`]: whether a name is free, so a create
//! form can refuse a clash before making anything.
//!
//! Later versions add computer use (screenshot, mouse, keyboard) for environments with
//! [`Capabilities::desktop`], at their own paths; the types are open where that matters (unknown
//! statuses read as `Unknown`).

use serde::{Deserialize, Serialize};

pub const LABEL: &str = "brxsys.environment-provider";
pub const VERSION: &str = "1";
/// The core's label, set to [`VERSION`]: how a provider finds the core to check names.
pub const CORE_LABEL: &str = "brxsys.environment-core";

pub const ENVIRONMENTS_PATH: &str = "/env/v1/environments";
pub const SHELL_RUN_PATH: &str = "/env/v1/shell/run";
pub const SHELL_WAIT_PATH: &str = "/env/v1/shell/wait";
pub const SHELL_SEND_PATH: &str = "/env/v1/shell/send";
pub const SHELL_CLOSE_PATH: &str = "/env/v1/shell/close";
pub const SHELL_LIST_PATH: &str = "/env/v1/shell/list";
pub const FILE_READ_PATH: &str = "/env/v1/files/read";
pub const FILE_WRITE_PATH: &str = "/env/v1/files/write";
/// On the core: `GET <NAMES_PATH>/<name>`.
pub const NAMES_PATH: &str = "/env/v1/names";

/// How long the core waits for [`ENVIRONMENTS_PATH`]; a provider slower than that shows as
/// unavailable.
pub const LIST_TIMEOUT_SECS: u64 = 5;
/// How long a shell call may wait for its command, at most: the core never asks for longer.
pub const MAX_SHELL_TIMEOUT_SECS: u64 = 600;
/// The most a file read or write carries; the core never asks for more.
pub const MAX_FILE_BYTES: u64 = 10 * 1024 * 1024;
/// The biggest request body a provider must take: a [`FileWrite`] of [`MAX_FILE_BYTES`] is about
/// 13.4 MB in base64, and JSON around it. Raise the web framework's default to this (axum's is
/// 2 MB: `DefaultBodyLimit::max(MAX_BODY_BYTES)`).
pub const MAX_BODY_BYTES: usize = 16 * 1024 * 1024;
/// A session's shells close after this long without a call in that session.
pub const SHELL_IDLE_SECS: u64 = 30 * 60;
/// How many shells a session may have open in one provider.
pub const MAX_SHELLS_PER_SESSION: usize = 10;

/// Whether `name` is a valid environment name: 1 to 63 lowercase letters, digits and `-`, starting
/// with a letter and not ending with `-` (as Incus names, and DNS labels). The core ignores
/// environments with other names, so providers check their create forms with this.
pub fn valid_name(name: &str) -> bool {
    name.len() <= 63
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && !name.ends_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Whether `path` can be an iframe's path in a provider: absolute in the package (`/…`), not
/// another host (`//…`), and with no scheme or backslash.
pub fn valid_ui_path(path: &str) -> bool {
    path.starts_with('/')
        && !path.starts_with("//")
        && !path.contains('\\')
        && !path.chars().any(char::is_control)
}

/// Whether a shell name is valid: up to 32 letters, digits, `-` and `_`.
pub fn valid_shell_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// What `GET` [`ENVIRONMENTS_PATH`] answers.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct EnvironmentList {
    /// The provider's name for people, e.g. `Incus`; the package's name when empty.
    #[serde(default)]
    pub name: String,
    /// The create iframe's path in the provider's package (e.g. `/create`): step 2 of the core's
    /// *New environment* modal. None when it can't make environments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub create_url: Option<String>,
    #[serde(default)]
    pub environments: Vec<Environment>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Environment {
    /// Unique across all providers; see [`valid_name`].
    pub name: String,
    pub status: Status,
    /// Why it's in this status, when that needs saying, e.g. why it's unavailable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Whether commands can run and files be used now (e.g. a VM that's running but still boots
    /// isn't ready yet).
    #[serde(default)]
    pub ready: bool,
    /// Short facts for the list and the model, e.g. `debian/13`, `2 CPUs`, `10.0.0.5`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub details: Vec<String>,
    #[serde(default)]
    pub capabilities: Capabilities,
    /// The detail iframe's path in the provider's package, e.g. `/environments/dev`: the whole
    /// content of the core's page for this environment.
    pub detail_url: String,
    /// A page in the provider's package with only the environment's screen (and its toolbar),
    /// filling its frame, e.g. `/environments/dev/screen-only`: for other packages' pages to embed.
    /// Only with [`Capabilities::desktop`]; see [`valid_ui_path`]. The core passes it on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen_url: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Creating,
    Starting,
    Running,
    Stopping,
    Stopped,
    /// It's there but something's wrong with it; the reason says what.
    Error,
    /// It can't be reached now (e.g. a remote machine that's down, a changed host key); the
    /// reason says why.
    Unavailable,
    /// A status from a newer version of the API.
    #[serde(other)]
    Unknown,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Creating => "creating",
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Stopping => "stopping",
            Self::Stopped => "stopped",
            Self::Error => "error",
            Self::Unavailable => "unavailable",
            Self::Unknown => "unknown",
        }
    }
}

/// What a provider can do with an environment; the core and its tools only offer that. Shells
/// and files are there for every environment that's ready.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(default)]
pub struct Capabilities {
    /// An interactive terminal, in its detail page.
    pub terminal: bool,
    /// A screen, in its detail page; later also computer use.
    pub desktop: bool,
    /// The provider makes and deletes it (rather than connecting to one that's there).
    pub create_delete: bool,
    pub start_stop: bool,
    pub snapshots: bool,
    /// Its CPUs, memory and disk can be changed.
    pub resources: bool,
}

/// Which of a session's shells a call is about. The session is the core's, opaque: shells are
/// kept per session, environment and name.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ShellTarget {
    pub environment: String,
    pub session: String,
    /// See [`valid_shell_name`].
    pub shell: String,
}

/// Runs a command in a persistent bash shell, as root, opening the shell first if it isn't open
/// (or ended). It keeps its state between commands like a terminal (working directory,
/// variables, background jobs). Waits up to the timeout: a command that doesn't finish keeps
/// running, and later calls get its output.
///
/// Every command gets the same environment, whatever the provider: `BRX_URL` and `BRX_API_KEY`
/// reach the system and its packages (see the epic), no pager, and apt doesn't ask.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ShellRun {
    #[serde(flatten)]
    pub target: ShellTarget,
    /// Bash, any number of lines, run as one command.
    pub command: String,
    pub timeout_secs: u64,
}

/// Waits for the command running in the shell, up to the timeout, and takes the output it wrote
/// since the last call.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ShellWait {
    #[serde(flatten)]
    pub target: ShellTarget,
    pub timeout_secs: u64,
}

/// Sends input to the command running in the shell (as typed), then Ctrl-C if `interrupt`, then
/// waits like [`ShellWait`]. At least one of the two is given.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ShellSend {
    #[serde(flatten)]
    pub target: ShellTarget,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub interrupt: bool,
    pub timeout_secs: u64,
}

/// Closes the shell, ending whatever runs in it. Closing one that isn't open is an error.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ShellClose {
    #[serde(flatten)]
    pub target: ShellTarget,
}

/// The session's open shells in an environment.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ShellList {
    pub environment: String,
    pub session: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ShellInfo {
    pub name: String,
    /// Whether a command runs in it now.
    pub running: bool,
}

/// How a shell call left the shell.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct ShellReport {
    /// What the command wrote (stdout and stderr together) since the last call. A provider keeps
    /// the start and the end of long output and drops the middle, saying so in the text; the core
    /// cuts it further to what the model sees.
    #[serde(default)]
    pub output: String,
    pub status: ShellStatus,
    /// Set when the shell is new because the last one with this name ended: why it ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaced: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ShellStatus {
    /// The command finished with this exit code.
    Exited { code: i64 },
    /// It's still running after the timeout.
    Running,
    /// Nothing is running in the shell (a wait or send with no command).
    #[default]
    Idle,
    /// The shell is gone (its process ended, the environment stopped), with why.
    Ended { reason: String },
    /// A state from a newer version of the API.
    #[serde(other)]
    Unknown,
}

/// Reads a file, or a directory's entries.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FileRead {
    pub environment: String,
    /// Absolute.
    pub path: String,
    /// A bigger file is answered with [`Entry::TooBig`] instead of its content.
    pub max_bytes: u64,
}

/// What's at a path.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Entry {
    /// A file (links followed), with its content in base64.
    File {
        #[serde(with = "base64_bytes")]
        content: Vec<u8>,
    },
    /// A file over the read's `max_bytes`.
    TooBig { size: u64 },
    /// A directory's entries' names (not `.` and `..`), in any order.
    Directory { entries: Vec<String> },
    /// A link that doesn't lead to a file or directory, with where it points.
    Symlink { target: String },
    /// Nothing's there.
    Missing,
}

/// Writes a file: replaces it if it's there, keeping its owner and mode, or makes it (owned by
/// root, mode 0644) with the directories it goes in that aren't there (root's, 0755). Writing
/// over a directory is an error.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FileWrite {
    pub environment: String,
    /// Absolute.
    pub path: String,
    /// In base64 on the wire.
    #[serde(with = "base64_bytes")]
    pub content: Vec<u8>,
}

/// What the core's `GET` [`NAMES_PATH`]`/<name>` answers.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct NameCheck {
    pub name: String,
    /// Valid, and no provider has an environment with it.
    pub available: bool,
    /// The provider (package) that has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// Why it isn't available, as a sentence for a form.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Bytes as a base64 string (standard alphabet, padded).
pub mod base64_bytes {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&STANDARD.encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(deserializer)?;
        STANDARD.decode(text).map_err(D::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reads_and_writes_the_wire_format() {
        let list: EnvironmentList = serde_json::from_value(json!({
            "name": "Incus",
            "environments": [{
                "name": "dev", "status": "hibernating", "detail_url": "/environments/dev",
                "capabilities": {"terminal": true, "teleport": true},
            }],
        }))
        .unwrap();
        let env = &list.environments[0];
        assert_eq!(env.status, Status::Unknown);
        assert!(env.capabilities.terminal && !env.capabilities.desktop);
        assert!(!env.ready);
        assert_eq!(list.create_url, None);
        assert_eq!(env.screen_url, None);
        let wire = serde_json::to_value(env).unwrap();
        assert!(wire.get("screen_url").is_none(), "{wire}");

        let run = ShellRun {
            target: ShellTarget {
                environment: "dev".into(),
                session: "s".into(),
                shell: "main".into(),
            },
            command: "ls".into(),
            timeout_secs: 5,
        };
        assert_eq!(
            serde_json::to_value(&run).unwrap(),
            json!({"environment": "dev", "session": "s", "shell": "main", "command": "ls", "timeout_secs": 5})
        );

        let report: ShellReport = serde_json::from_value(
            json!({"output": "hi\n", "status": {"state": "exited", "code": 2}}),
        )
        .unwrap();
        assert_eq!(report.status, ShellStatus::Exited { code: 2 });
        let report: ShellReport =
            serde_json::from_value(json!({"status": {"state": "paused"}})).unwrap();
        assert_eq!(report.status, ShellStatus::Unknown);

        let entry = Entry::File {
            content: b"hi\0".to_vec(),
        };
        let wire = serde_json::to_value(&entry).unwrap();
        assert_eq!(wire, json!({"type": "file", "content": "aGkA"}));
        assert_eq!(serde_json::from_value::<Entry>(wire).unwrap(), entry);
        assert_eq!(
            serde_json::from_value::<Entry>(json!({"type": "missing"})).unwrap(),
            Entry::Missing
        );
    }

    #[test]
    fn checks_names_and_paths() {
        assert!(valid_name("dev") && valid_name("a-1"));
        assert!(!valid_name("") && !valid_name("1a") && !valid_name("a-") && !valid_name("Dev"));
        assert!(!valid_name(&"a".repeat(64)) && valid_name(&"a".repeat(63)));
        assert!(valid_ui_path("/create") && valid_ui_path("/environments/dev?tab=1"));
        assert!(!valid_ui_path("//evil.example/") && !valid_ui_path("https://x/"));
        assert!(!valid_ui_path("create") && !valid_ui_path("/\\evil"));
        assert!(valid_shell_name("main") && !valid_shell_name("a b") && !valid_shell_name(""));
    }
}
