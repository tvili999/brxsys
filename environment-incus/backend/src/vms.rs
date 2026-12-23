//! The environments: Incus VMs and (LXC) containers from a short list of images, both called VMs
//! here where it makes no difference. A terminal is a shell that Incus runs in it (through its
//! agent inside a VM), so it needs no SSH or network path. A VM's screen is QEMU's display, served
//! as VNC on a unix socket of its own (set up when the VM is made, see `create`). Containers are
//! made so that Docker runs in them (see `CONTAINER_CONFIG`); those of a desktop image have a screen
//! too, at the same place: a desktop set up in them after their first start (see `set_up_desktop`),
//! served as VNC on a unix socket in the container, which a proxy device brings out.

use std::{collections::BTreeMap, path::PathBuf, sync::Mutex, time::Duration};

use axum::{
    Json, Router,
    extract::{
        Path, Query, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{Method, StatusCode},
    response::Response,
    routing::{get, put},
};
use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
};
use tokio_tungstenite::tungstenite::Message as IncusMessage;

pub use brxsys_environment_provider_api::valid_name;

use crate::{
    AppState,
    error::ApiError,
    incus::{self, Answer, Incus},
    user::User,
};

/// Where the images come from: the public Incus image server.
const IMAGE_SERVER: &str = "https://images.linuxcontainers.org";

/// The kinds of environment Incus makes here, as Incus calls them.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum InstanceType {
    #[default]
    VirtualMachine,
    Container,
}

impl InstanceType {
    /// An instance's type, if it's one of these.
    fn of(instance: &Value) -> Option<Self> {
        match instance["type"].as_str()? {
            "virtual-machine" => Some(Self::VirtualMachine),
            "container" => Some(Self::Container),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::VirtualMachine => "virtual-machine",
            Self::Container => "container",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::VirtualMachine => "Virtual machine",
            Self::Container => "Container",
        }
    }
}

/// What a container is made with, so Docker (and `docker compose`) runs in it: nested containers,
/// and the device nodes and extended attributes its storage driver makes, done by Incus for it.
const CONTAINER_CONFIG: [(&str, &str); 3] = [
    ("security.nesting", "true"),
    ("security.syscalls.intercept.mknod", "true"),
    ("security.syscalls.intercept.setxattr", "true"),
];

#[derive(Serialize)]
struct Image {
    id: &'static str,
    name: &'static str,
    /// What it can be made into: the image server has a VM and a container build of most.
    types: &'static [InstanceType],
    /// What the create form says about it.
    note: Option<&'static str>,
    #[serde(skip)]
    alias: &'static str,
    /// Whether a desktop is set up in it after its first start (a container's; a VM's desktop
    /// image comes with one).
    #[serde(skip)]
    desktop: bool,
}

const BOTH: &[InstanceType] = &[InstanceType::VirtualMachine, InstanceType::Container];

/// The images a VM or container can be made from.
const IMAGES: &[Image] = &[
    Image {
        id: "debian-13",
        name: "Debian 13",
        types: BOTH,
        note: None,
        alias: "debian/13",
        desktop: false,
    },
    Image {
        id: "ubuntu-26.04",
        name: "Ubuntu 26.04 LTS",
        types: BOTH,
        note: None,
        alias: "ubuntu/26.04",
        desktop: false,
    },
    // The server has no container build of it.
    Image {
        id: "ubuntu-26.04-desktop",
        name: "Ubuntu 26.04 LTS desktop",
        types: &[InstanceType::VirtualMachine],
        note: None,
        alias: "ubuntu/26.04/desktop",
        desktop: false,
    },
    // Nor of a Debian desktop: the plain image, with a desktop set up in it (`set_up_desktop`).
    Image {
        id: "debian-13-desktop",
        name: "Debian 13 desktop",
        types: &[InstanceType::Container],
        note: Some(
            "XFCE and Chromium, on its Screen tab. They're installed after it starts, which takes \
             a minute or so; 4 GB of memory is enough for a few tabs.",
        ),
        alias: "debian/13",
        desktop: true,
    },
];

/// Which image a VM was made from, by id: kept in its config, for showing it.
const IMAGE_KEY: &str = "user.environment.image";

/// Where a desktop container's desktop is, in its config: `setup` until it's set up (also when that
/// failed, or the package restarted meanwhile: it's set up again when the package starts), then
/// `ready`. Kept in Incus, as what's being made is only known here until the package restarts.
const DESKTOP_KEY: &str = "user.environment.desktop";
const DESKTOP_SETUP: &str = "setup";
const DESKTOP_READY: &str = "ready";
/// The proxy device that brings a desktop container's VNC out to `Vms::vnc_socket`, where a VM's
/// screen is too.
const DESKTOP_DEVICE: &str = "desktop-vnc";
/// Where the desktop's VNC server listens in the container (see the setup script).
const DESKTOP_VNC: &str = "/run/desktop/vnc.sock";
/// What sets the desktop up in the container, and where it's put and logs to.
const DESKTOP_SCRIPT: &str = include_str!("desktop-setup.sh");
const DESKTOP_SCRIPT_PATH: &str = "/usr/local/sbin/brx-desktop-setup";
const DESKTOP_LOG: &str = "/var/log/brx-desktop-setup.log";
/// The progress shown while it's set up.
const INSTALLING_DESKTOP: &str = "Installing the desktop…";

const CPUS: (u32, u32) = (1, 64);
const MEMORY_GIB: (u32, u32) = (1, 256);
const DISK_GIB: (u32, u32) = (5, 2048);

const GIB: u64 = 1 << 30;

pub struct Vms {
    /// VMs being made, or that failed to be: Incus has them only partly, or not at all yet.
    creating: Mutex<BTreeMap<String, Creation>>,
    /// Where QEMU serves the VMs' screens, and desktop containers' proxy devices theirs, as
    /// `<name>.sock`.
    vnc_dir: PathBuf,
}

impl Vms {
    pub fn new(vnc_dir: PathBuf) -> Self {
        Self {
            creating: Mutex::default(),
            vnc_dir,
        }
    }

    fn vnc_socket(&self, name: &str) -> PathBuf {
        self.vnc_dir.join(format!("{name}.sock"))
    }
}

#[derive(Clone)]
struct Creation {
    kind: InstanceType,
    image: &'static str,
    /// Whether it has a screen once it's made.
    desktop: bool,
    cpus: u32,
    memory_gib: u32,
    /// None for a container whose disk isn't limited.
    disk_gib: Option<u32>,
    /// How far it got, as Incus says, e.g. "rootfs: 45% (12.30MB/s)".
    progress: Option<String>,
    error: Option<String>,
}

#[derive(Serialize)]
pub struct VmView {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: InstanceType,
    /// Incus' status in lowercase (running, stopped, starting, stopping, frozen, error), or
    /// `creating` and `failed` while it's being made.
    pub status: String,
    pub image: Option<String>,
    pub cpus: Option<u32>,
    /// Bytes.
    pub memory: Option<u64>,
    /// Bytes; none for a container whose disk isn't limited.
    pub disk: Option<u64>,
    /// Its IPv4 addresses on the package's network.
    pub addresses: Vec<String>,
    /// Whether it can run commands, which the terminal needs: once a VM has booted (Incus' agent in
    /// it answers), as soon as a container runs.
    pub agent: bool,
    /// How far it got being made, as Incus says, e.g. "rootfs: 45% (12.30MB/s)".
    pub progress: Option<String>,
    /// Why it couldn't be made.
    pub error: Option<String>,
    /// Whether it has a screen: every VM, and the containers of a desktop image.
    pub desktop: bool,
    created_at: Option<String>,
}

impl VmView {
    fn creating(name: &str, creation: &Creation) -> Self {
        Self {
            name: name.to_owned(),
            kind: creation.kind,
            status: if creation.error.is_some() {
                "failed"
            } else {
                "creating"
            }
            .into(),
            image: image_name(creation.image),
            cpus: Some(creation.cpus),
            memory: Some(u64::from(creation.memory_gib) * GIB),
            disk: creation.disk_gib.map(|disk| u64::from(disk) * GIB),
            addresses: Vec::new(),
            agent: false,
            progress: creation.progress.clone(),
            error: creation.error.clone(),
            desktop: creation.desktop,
            created_at: None,
        }
    }

    /// From an instance of one of the types, with its state (`recursion=1` for one, `recursion=2`
    /// for a list).
    fn from_instance(instance: &Value, kind: InstanceType) -> Self {
        let config = &instance["config"];
        let text = |value: &Value| value.as_str().map(str::to_owned);
        let state = &instance["state"];
        let status = instance["status"]
            .as_str()
            .unwrap_or_default()
            .to_lowercase();
        let addresses = state["network"]
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(interface, _)| *interface != "lo")
            .flat_map(|(_, network)| network["addresses"].as_array().into_iter().flatten())
            .filter(|address| address["family"] == "inet" && address["scope"] == "global")
            .filter_map(|address| text(&address["address"]))
            .collect();
        let desktop = config[DESKTOP_KEY].as_str();
        // A desktop container whose desktop isn't set up is still being made, even when this
        // package doesn't know it (yet), e.g. right after it restarted.
        let (status, progress) = match desktop {
            Some(DESKTOP_SETUP) => ("creating".to_owned(), Some(INSTALLING_DESKTOP.to_owned())),
            _ => (status, None),
        };
        Self {
            name: text(&instance["name"]).unwrap_or_default(),
            kind,
            agent: status == "running" && state["processes"].as_i64().is_some_and(|n| n > 0),
            status,
            image: config[IMAGE_KEY]
                .as_str()
                .and_then(image_name)
                .or_else(|| text(&config["image.description"])),
            cpus: config["limits.cpu"]
                .as_str()
                .and_then(|cpus| cpus.parse().ok()),
            memory: config["limits.memory"].as_str().and_then(parse_size),
            disk: instance["expanded_devices"]["root"]["size"]
                .as_str()
                .and_then(parse_size),
            addresses,
            progress,
            error: None,
            desktop: kind == InstanceType::VirtualMachine || desktop.is_some(),
            created_at: text(&instance["created_at"]),
        }
    }
}

fn image_name(id: &str) -> Option<String> {
    IMAGES
        .iter()
        .find(|image| image.id == id)
        .map(|image| image.name.to_owned())
}

/// A size as Incus takes it, e.g. `4GiB`, `500MB` or bytes.
fn parse_size(size: &str) -> Option<u64> {
    let digits = size
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(size.len());
    let (number, unit) = size.split_at(digits);
    let multiplier: u64 = match unit {
        "" | "B" => 1,
        "kB" => 1000,
        "MB" => 1000_u64.pow(2),
        "GB" => 1000_u64.pow(3),
        "TB" => 1000_u64.pow(4),
        "KiB" => 1 << 10,
        "MiB" => 1 << 20,
        "GiB" => 1 << 30,
        "TiB" => 1 << 40,
        _ => return None,
    };
    number.parse::<u64>().ok()?.checked_mul(multiplier)
}

/// A VM's name from the path; any other is none of them.
fn checked(name: String) -> Result<String, ApiError> {
    if valid_name(&name) {
        Ok(name)
    } else {
        Err(ApiError::NotFound)
    }
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/types", get(types))
        .route("/images", get(images))
        .route("/vms", get(list).post(create))
        .route("/vms/{name}", get(show).delete(remove))
        .route("/vms/{name}/state", put(change_state))
        .route("/vms/{name}/resources", put(change_resources))
        .route("/vms/{name}/terminal", get(terminal))
        .route("/vms/{name}/screen", get(screen))
}

async fn images(_user: User) -> Json<&'static [Image]> {
    Json(IMAGES)
}

/// A kind of environment, as the create form offers it.
#[derive(Serialize)]
struct TypeView {
    id: InstanceType,
    name: &'static str,
    desktop: bool,
    /// Whether its disk size can be set (and is then kept to).
    disk_size: bool,
}

async fn types(
    _user: User,
    State(state): State<AppState>,
) -> Result<Json<Vec<TypeView>>, ApiError> {
    let container_disk = container_disk_size(&state).await?;
    Ok(Json(vec![
        TypeView {
            id: InstanceType::VirtualMachine,
            name: InstanceType::VirtualMachine.label(),
            desktop: true,
            disk_size: true,
        },
        TypeView {
            id: InstanceType::Container,
            name: InstanceType::Container.label(),
            // With a desktop image.
            desktop: true,
            disk_size: container_disk,
        },
    ]))
}

/// Whether the storage pool keeps containers to a disk size. A VM's disk is a file (or volume) of
/// that size on any pool; a container's is a directory tree, which the `dir` driver (what this
/// package sets up) only limits with project quotas, and when the filesystem has none, Incus
/// takes the size and doesn't keep to it. So with `dir`, containers get no size at all.
async fn container_disk_size(state: &AppState) -> Result<bool, ApiError> {
    let pool = state.incus.get("/1.0/storage-pools/default").await?;
    Ok(pool["driver"] != "dir")
}

const NO_CONTAINER_DISK: &str =
    "the storage pool can't limit a container's disk: it uses what it needs of the package's";

async fn list(_user: User, State(state): State<AppState>) -> Result<Json<Vec<VmView>>, ApiError> {
    Ok(Json(all(&state).await?))
}

/// The VMs, by name, also those being made.
pub async fn all(state: &AppState) -> Result<Vec<VmView>, ApiError> {
    let instances = state.incus.get("/1.0/instances?recursion=2").await?;
    let mut vms: BTreeMap<String, VmView> = instances
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|instance| Some(VmView::from_instance(instance, InstanceType::of(instance)?)))
        .map(|vm| (vm.name.clone(), vm))
        .collect();
    // In place of what Incus has of them so far.
    for (name, creation) in state.vms.creating.lock().unwrap().iter() {
        vms.insert(name.clone(), VmView::creating(name, creation));
    }
    Ok(vms.into_values().collect())
}

pub async fn find(state: &AppState, name: &str) -> Result<VmView, ApiError> {
    if let Some(creation) = state.vms.creating.lock().unwrap().get(name) {
        return Ok(VmView::creating(name, creation));
    }
    let instance = state
        .incus
        .get(&format!("/1.0/instances/{name}?recursion=1"))
        .await?;
    let kind = InstanceType::of(&instance).ok_or(ApiError::NotFound)?;
    Ok(VmView::from_instance(&instance, kind))
}

async fn show(
    _user: User,
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> Result<Json<VmView>, ApiError> {
    Ok(Json(find(&state, &checked(name)?).await?))
}

#[derive(Deserialize)]
struct CreateRequest {
    name: String,
    /// A VM unless it says otherwise.
    #[serde(default, rename = "type")]
    kind: InstanceType,
    image: String,
    cpus: u32,
    memory_gib: u32,
    /// A VM needs one; a container has one only where the storage pool keeps to it.
    disk_gib: Option<u32>,
}

/// Starts making the VM or container, and starts it once it's made. It shows up as `creating`
/// until then: the image may have to be downloaded first. Its name must be free in this Incus (any
/// instance type) and with the environment core (across all providers).
async fn create(
    _user: User,
    State(state): State<AppState>,
    Json(req): Json<CreateRequest>,
) -> Result<StatusCode, ApiError> {
    if !valid_name(&req.name) {
        return Err(ApiError::BadRequest(
            "the name must be at most 63 lowercase letters, digits and dashes, starting with a \
             letter and not ending with a dash"
                .into(),
        ));
    }
    let image = IMAGES
        .iter()
        .find(|image| image.id == req.image)
        .ok_or_else(|| ApiError::BadRequest(format!("unknown image {:?}", req.image)))?;
    if !image.types.contains(&req.kind) {
        let only = match req.kind {
            InstanceType::VirtualMachine => "containers",
            InstanceType::Container => "virtual machines",
        };
        return Err(ApiError::BadRequest(format!(
            "{} is only for {only}",
            image.name
        )));
    }
    for (value, (min, max), what) in [
        (Some(req.cpus), CPUS, "CPUs"),
        (Some(req.memory_gib), MEMORY_GIB, "GiB of memory"),
        (req.disk_gib, DISK_GIB, "GiB of disk"),
    ] {
        if let Some(value) = value
            && !(min..=max).contains(&value)
        {
            return Err(ApiError::BadRequest(format!(
                "it can have {min}-{max} {what}"
            )));
        }
    }
    match req.kind {
        InstanceType::VirtualMachine if req.disk_gib.is_none() => {
            return Err(ApiError::BadRequest("a VM needs a disk size".into()));
        }
        InstanceType::Container
            if req.disk_gib.is_some() && !container_disk_size(&state).await? =>
        {
            return Err(ApiError::BadRequest(NO_CONTAINER_DISK.into()));
        }
        _ => {}
    }
    let taken = || {
        ApiError::Conflict(format!(
            "there's already an environment called {}",
            req.name
        ))
    };
    match state
        .incus
        .get(&format!("/1.0/instances/{}", req.name))
        .await
    {
        Ok(_) => return Err(taken()),
        Err(err) if err.status == 404 => {}
        Err(err) => return Err(err.into()),
    }
    if state.vms.creating.lock().unwrap().contains_key(&req.name) {
        return Err(taken());
    }
    // Asked before the name is held in `creating`: the core's check lists this provider's
    // environments too, and would find the VM's own reservation there.
    if let Some(error) = state.core.name_taken(&req.name).await {
        return Err(ApiError::Conflict(error));
    }
    {
        // Checked again: another request for the same name may have got here meanwhile.
        let mut creating = state.vms.creating.lock().unwrap();
        if creating.contains_key(&req.name) {
            return Err(taken());
        }
        creating.insert(
            req.name.clone(),
            Creation {
                kind: req.kind,
                image: image.id,
                desktop: req.kind == InstanceType::VirtualMachine || image.desktop,
                cpus: req.cpus,
                memory_gib: req.memory_gib,
                disk_gib: req.disk_gib,
                progress: None,
                error: None,
            },
        );
    }
    let mut config = json!({
        "limits.cpu": req.cpus.to_string(),
        "limits.memory": format!("{}GiB", req.memory_gib),
        IMAGE_KEY: image.id,
    });
    match req.kind {
        InstanceType::VirtualMachine => {
            // QEMU serves the VM's display as VNC too, next to Incus' own SPICE.
            let vnc = state.vms.vnc_socket(&req.name);
            config["raw.qemu"] = json!(format!("-vnc unix:{}", vnc.display()));
        }
        InstanceType::Container => {
            for (key, value) in CONTAINER_CONFIG {
                config[key] = json!(value);
            }
            if image.desktop {
                config[DESKTOP_KEY] = json!(DESKTOP_SETUP);
            }
        }
    }
    let mut devices = serde_json::Map::new();
    let mut body = json!({
        "name": req.name,
        "type": req.kind.as_str(),
        "start": true,
        "source": {
            "type": "image",
            "alias": image.alias,
            "server": IMAGE_SERVER,
            "protocol": "simplestreams",
            "mode": "pull",
        },
        "config": config,
    });
    if let Some(disk_gib) = req.disk_gib {
        devices.insert(
            "root".into(),
            json!({
                "type": "disk",
                "path": "/",
                "pool": "default",
                "size": format!("{disk_gib}GiB"),
            }),
        );
    }
    if req.kind == InstanceType::Container && image.desktop {
        // The desktop's VNC, where a VM's screen is: the screen's websocket is the same for both.
        // It's there from the start (and after every start) and connects to the container's
        // socket per connection, so it's fine that the desktop comes later.
        let vnc = state.vms.vnc_socket(&req.name);
        devices.insert(
            DESKTOP_DEVICE.into(),
            json!({
                "type": "proxy",
                "listen": format!("unix:{}", vnc.display()),
                "connect": format!("unix:{DESKTOP_VNC}"),
                "bind": "host",
                "mode": "0660",
            }),
        );
    }
    if !devices.is_empty() {
        body["devices"] = Value::Object(devices);
    }
    match state
        .incus
        .request(Method::POST, "/1.0/instances", Some(&body))
        .await
    {
        Ok(Answer::Async { operation, .. }) => {
            tracing::info!(
                name = req.name,
                kind = req.kind.as_str(),
                image = image.id,
                "creating"
            );
            tokio::spawn(follow_creation(
                state.clone(),
                req.name,
                operation,
                image.desktop,
            ));
        }
        Ok(Answer::Sync(_)) => {
            state.vms.creating.lock().unwrap().remove(&req.name);
        }
        Err(err) => {
            state.vms.creating.lock().unwrap().remove(&req.name);
            return Err(err.into());
        }
    }
    Ok(StatusCode::ACCEPTED)
}

/// Keeps the VM's progress up to date until it's made, and sets up its desktop if it gets one (see
/// `set_up_desktop`); then it's Incus' alone. If it failed, the error stays until the VM is
/// deleted.
async fn follow_creation(state: AppState, name: String, operation: String, desktop: bool) {
    let set = |update: &dyn Fn(&mut Creation)| {
        if let Some(creation) = state.vms.creating.lock().unwrap().get_mut(&name) {
            update(creation);
        }
    };
    loop {
        // Looked at every second; Incus' wait with a timeout answers an error while it's running.
        let error = match state.incus.get(&operation).await {
            Ok(operation) => match operation["status"].as_str() {
                Some("Success") => {
                    tracing::info!(name, "created VM");
                    if desktop {
                        finish_desktop(&state, &name).await;
                    } else {
                        state.vms.creating.lock().unwrap().remove(&name);
                    }
                    return;
                }
                Some("Running" | "Pending") => {
                    let progress = operation["metadata"]
                        .as_object()
                        .into_iter()
                        .flatten()
                        .find(|(key, _)| key.ends_with("_progress"))
                        .and_then(|(_, value)| value.as_str())
                        .map(str::to_owned);
                    set(&|creation| creation.progress.clone_from(&progress));
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    continue;
                }
                _ => operation["err"]
                    .as_str()
                    .filter(|err| !err.is_empty())
                    .unwrap_or("it failed")
                    .to_owned(),
            },
            Err(err) => err.message,
        };
        tracing::warn!(name, error, "couldn't create VM");
        set(&|creation| {
            creation.progress = None;
            creation.error = Some(error.clone());
        });
        return;
    }
}

/// Sets up the desktop of a desktop container that's made, showing it as creating meanwhile; it's
/// then made, or failed with why.
async fn finish_desktop(state: &AppState, name: &str) {
    let set = |update: &dyn Fn(&mut Creation)| {
        if let Some(creation) = state.vms.creating.lock().unwrap().get_mut(name) {
            update(creation);
        }
    };
    set(&|creation| {
        creation.progress = Some(INSTALLING_DESKTOP.into());
        creation.error = None;
    });
    match set_up_desktop(state, name).await {
        Ok(()) => {
            tracing::info!(name, "set up the desktop");
            state.vms.creating.lock().unwrap().remove(name);
        }
        Err(error) => {
            tracing::warn!(name, error, "couldn't set up the desktop");
            set(&|creation| {
                creation.progress = None;
                creation.error = Some(error.clone());
            });
        }
    }
}

/// Sets the desktop up in the container: starts it if it's off, runs the setup script in it, and
/// marks it as set up in its config. The script can run again, so this is also how an unfinished
/// setup is finished (`resume_desktops`).
async fn set_up_desktop(state: &AppState, name: &str) -> Result<(), String> {
    let incus = &state.incus;
    let path = format!("/1.0/instances/{name}");
    let instance = incus.get(&path).await.map_err(|err| err.message)?;
    if instance["status"] != "Running" {
        let start = json!({ "action": "start" });
        incus
            .run(Method::PUT, &format!("{path}/state"), Some(&start))
            .await
            .map_err(|err| format!("it didn't start: {err}"))?;
    }
    // Its init has to be up for the script to run; a container's is at once.
    for _ in 0..30 {
        let running = incus
            .get(&format!("{path}/state"))
            .await
            .map_err(|err| err.message)?;
        if running["processes"].as_i64().is_some_and(|n| n > 0) {
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    let root = incus::Owner {
        uid: 0,
        gid: 0,
        mode: 0o755,
    };
    incus
        .write_file(name, DESKTOP_SCRIPT_PATH, DESKTOP_SCRIPT.into(), root)
        .await
        .map_err(|err| format!("couldn't put the setup script in it: {err}"))?;
    let exec = json!({
        "command": ["/bin/bash", DESKTOP_SCRIPT_PATH],
        "interactive": false,
        "wait-for-websocket": false,
        "record-output": false,
    });
    let done = incus
        .run(Method::POST, &format!("{path}/exec"), Some(&exec))
        .await
        .map_err(|err| format!("the setup didn't run: {err}"))?;
    let code = done["return"].as_i64().unwrap_or(-1);
    if code != 0 {
        // The end of its log says why.
        let log = match incus.read_file(name, DESKTOP_LOG).await {
            Ok(incus::Entry::File { contents, .. }) => {
                String::from_utf8_lossy(&contents).into_owned()
            }
            _ => String::new(),
        };
        let tail = last_chars(&last_lines(&log, 3), 400);
        return Err(if tail.is_empty() {
            format!("the desktop couldn't be set up (exit code {code})")
        } else {
            format!("the desktop couldn't be set up (exit code {code}): {tail}")
        });
    }
    let ready = json!({ "config": { DESKTOP_KEY: DESKTOP_READY } });
    incus
        .run(Method::PATCH, &path, Some(&ready))
        .await
        .map_err(|err| err.message)?;
    Ok(())
}

/// The last `n` lines of `text` that say something, joined by spaces.
fn last_lines(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    lines[lines.len().saturating_sub(n)..].join(" ")
}

/// At most the last `n` characters of `text`, with an ellipsis before them if it was longer (a log
/// line can be long).
fn last_chars(text: &str, n: usize) -> String {
    let count = text.chars().count();
    if count <= n {
        return text.to_owned();
    }
    let start = text.char_indices().nth(count - n).map_or(0, |(at, _)| at);
    format!("…{}", &text[start..])
}

/// Finishes the setup of the desktop containers that aren't set up, e.g. because the package
/// restarted in the middle of it (a deploy does that): what was being made was only known here.
/// Waits for Incus to answer first, as it starts next to the app.
pub async fn resume_desktops(state: AppState) {
    let mut instances = None;
    for _ in 0..60 {
        match state.incus.get("/1.0/instances?recursion=1").await {
            Ok(list) => {
                instances = Some(list);
                break;
            }
            Err(_) => tokio::time::sleep(Duration::from_secs(5)).await,
        }
    }
    let Some(instances) = instances else {
        tracing::warn!("Incus didn't answer; unfinished desktops aren't set up");
        return;
    };
    for instance in instances.as_array().into_iter().flatten() {
        let config = &instance["config"];
        if InstanceType::of(instance) != Some(InstanceType::Container)
            || config[DESKTOP_KEY] != DESKTOP_SETUP
        {
            continue;
        }
        let Some(name) = instance["name"].as_str().map(str::to_owned) else {
            continue;
        };
        let size = |value: &Value| value.as_str().and_then(parse_size);
        let creation = Creation {
            kind: InstanceType::Container,
            image: config[IMAGE_KEY]
                .as_str()
                .and_then(|id| IMAGES.iter().find(|image| image.id == id))
                .map_or("debian-13-desktop", |image| image.id),
            desktop: true,
            cpus: config["limits.cpu"]
                .as_str()
                .and_then(|cpus| cpus.parse().ok())
                .unwrap_or(1),
            memory_gib: size(&config["limits.memory"]).map_or(0, |bytes| (bytes / GIB) as u32),
            disk_gib: size(&instance["expanded_devices"]["root"]["size"])
                .map(|bytes| (bytes / GIB) as u32),
            progress: Some(INSTALLING_DESKTOP.into()),
            error: None,
        };
        {
            let mut creating = state.vms.creating.lock().unwrap();
            if creating.contains_key(&name) {
                continue;
            }
            creating.insert(name.clone(), creation);
        }
        tracing::info!(name, "finishing the desktop's setup");
        let state = state.clone();
        tokio::spawn(async move { finish_desktop(&state, &name).await });
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Action {
    Start,
    Stop,
    Restart,
}

#[derive(Deserialize)]
struct StateRequest {
    action: Action,
}

/// Starts, stops or restarts the VM. Stopping asks the VM to shut down, and turns it off if it
/// hasn't within 30 s.
async fn change_state(
    _user: User,
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(req): Json<StateRequest>,
) -> Result<Json<VmView>, ApiError> {
    let name = checked(name)?;
    let vm = find(&state, &name).await?;
    if matches!(vm.status.as_str(), "creating" | "failed") {
        return Err(ApiError::Conflict("it isn't made yet".into()));
    }
    // Starting a running VM or stopping a stopped one is already done; restarting needs it on.
    match (&req.action, vm.status.as_str()) {
        (Action::Start, "running") | (Action::Stop, "stopped") => return Ok(Json(vm)),
        (Action::Restart, "stopped") => {
            return Err(ApiError::Conflict(
                "it isn't running: start it instead".into(),
            ));
        }
        _ => {}
    }
    let path = format!("/1.0/instances/{name}/state");
    let action = match req.action {
        Action::Start => "start",
        Action::Stop => "stop",
        Action::Restart => "restart",
    };
    let result = match req.action {
        Action::Start => {
            let body = json!({ "action": action });
            state.incus.run(Method::PUT, &path, Some(&body)).await
        }
        Action::Stop | Action::Restart => {
            let gently = json!({ "action": action, "timeout": 30 });
            match state.incus.run(Method::PUT, &path, Some(&gently)).await {
                Ok(done) => Ok(done),
                Err(err) => {
                    tracing::info!(name, error = %err, "VM didn't shut down; forcing it");
                    let forced = json!({ "action": action, "force": true });
                    state.incus.run(Method::PUT, &path, Some(&forced)).await
                }
            }
        }
    };
    result?;
    tracing::info!(name, action, "changed VM state");
    Ok(Json(find(&state, &name).await?))
}

/// New resources for a VM; what's left out stays.
#[derive(Deserialize)]
struct ResourcesRequest {
    cpus: Option<u32>,
    memory_gib: Option<u32>,
    disk_gib: Option<u32>,
}

/// Changes the VM's CPUs and memory, and grows its disk. Only while it's stopped: the `dir` pool
/// can't grow the disk of a running VM, and a running VM keeps the CPUs and memory it booted with.
/// The images grow their root partition and filesystem to fit when they boot (`incus-growpart`),
/// so the space is there once it's started again. Disks don't shrink. A container's limits apply
/// at once, so it may run; its disk only changes where the pool keeps to a size.
async fn change_resources(
    _user: User,
    State(state): State<AppState>,
    Path(name): Path<String>,
    Json(req): Json<ResourcesRequest>,
) -> Result<Json<VmView>, ApiError> {
    let name = checked(name)?;
    for (value, (min, max), what) in [
        (req.cpus, CPUS, "CPUs"),
        (req.memory_gib, MEMORY_GIB, "GiB of memory"),
        (req.disk_gib, DISK_GIB, "GiB of disk"),
    ] {
        if let Some(value) = value
            && !(min..=max).contains(&value)
        {
            return Err(ApiError::BadRequest(format!(
                "it can have {min}-{max} {what}"
            )));
        }
    }
    let vm = find(&state, &name).await?;
    match vm.status.as_str() {
        "creating" | "failed" => return Err(ApiError::Conflict("it isn't made yet".into())),
        _ if vm.kind == InstanceType::Container => {
            if req.disk_gib.is_some() && !container_disk_size(&state).await? {
                return Err(ApiError::BadRequest(NO_CONTAINER_DISK.into()));
            }
        }
        "stopped" => {}
        _ => {
            return Err(ApiError::Conflict(
                "stop it first: its resources can only change while it's off".into(),
            ));
        }
    }
    let mut config = serde_json::Map::new();
    if let Some(cpus) = req.cpus {
        config.insert("limits.cpu".into(), json!(cpus.to_string()));
    }
    if let Some(memory) = req.memory_gib {
        config.insert("limits.memory".into(), json!(format!("{memory}GiB")));
    }
    let mut body = json!({ "config": config });
    if let Some(disk_gib) = req.disk_gib {
        let size = u64::from(disk_gib) * GIB;
        let current = vm.disk.unwrap_or(0);
        if size < current {
            return Err(ApiError::BadRequest(format!(
                "its disk can only grow: it has {} GiB now",
                current.div_ceil(GIB)
            )));
        }
        if size > current {
            // The root device as it has it (also when it comes from a profile), with the new
            // size: set on the VM itself, that's what Incus resizes.
            let instance = state
                .incus
                .get(&format!("/1.0/instances/{name}?recursion=1"))
                .await?;
            let mut root = instance["expanded_devices"]["root"].clone();
            if !root.is_object() {
                return Err(ApiError::Conflict("it has no root disk".into()));
            }
            root["size"] = json!(format!("{disk_gib}GiB"));
            body["devices"] = json!({ "root": root });
        }
    }
    state
        .incus
        .run(
            Method::PATCH,
            &format!("/1.0/instances/{name}"),
            Some(&body),
        )
        .await?;
    tracing::info!(name, ?req.cpus, ?req.memory_gib, ?req.disk_gib, "changed resources");
    Ok(Json(find(&state, &name).await?))
}

/// Deletes the VM or container with its disk, turning it off first. One that failed to be made is
/// forgotten, with whatever Incus has of it.
async fn remove(
    _user: User,
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> Result<StatusCode, ApiError> {
    let name = checked(name)?;
    let failed = {
        let mut creating = state.vms.creating.lock().unwrap();
        match creating.get(&name) {
            Some(creation) if creation.error.is_none() => {
                return Err(ApiError::Conflict("it's still being made".into()));
            }
            Some(_) => creating.remove(&name).is_some(),
            None => false,
        }
    };
    let instance = match state.incus.get(&format!("/1.0/instances/{name}")).await {
        Ok(instance) => instance,
        Err(err) if err.status == 404 && failed => return Ok(StatusCode::NO_CONTENT),
        Err(err) => return Err(err.into()),
    };
    if InstanceType::of(&instance).is_none() {
        return Err(ApiError::NotFound);
    }
    if instance["status"] != "Stopped" {
        let body = json!({ "action": "stop", "force": true });
        let path = format!("/1.0/instances/{name}/state");
        state.incus.run(Method::PUT, &path, Some(&body)).await?;
    }
    state
        .incus
        .run(Method::DELETE, &format!("/1.0/instances/{name}"), None)
        .await?;
    // QEMU, and a desktop container's proxy device, leave the screen's socket behind.
    let _ = tokio::fs::remove_file(state.vms.vnc_socket(&name)).await;
    tracing::info!(name, "deleted");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct TerminalSize {
    cols: u16,
    rows: u16,
}

/// What the page sends besides keystrokes (binary messages), as text messages.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum TerminalControl {
    Resize { cols: u16, rows: u16 },
}

/// A root shell in the VM or container, as a websocket: binary messages are the terminal's input and output,
/// text messages control it (`{"type": "resize", "cols", "rows"}`). When the shell can't start,
/// e.g. while the VM boots, it gets `{"type": "error", "message"}` before closing.
async fn terminal(
    _user: User,
    State(state): State<AppState>,
    Path(name): Path<String>,
    Query(size): Query<TerminalSize>,
    upgrade: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    let name = checked(name)?;
    Ok(upgrade.on_upgrade(move |mut socket| async move {
        if let Err(error) = run_shell(&state.incus, &name, size, &mut socket).await {
            tracing::info!(name, error, "terminal ended");
            let message = json!({ "type": "error", "message": error }).to_string();
            let _ = socket.send(Message::Text(message.into())).await;
        }
        let _ = socket.send(Message::Close(None)).await;
    }))
}

async fn run_shell(
    incus: &Incus,
    name: &str,
    size: TerminalSize,
    socket: &mut WebSocket,
) -> Result<(), String> {
    // As `incus shell` does: a login shell for root.
    let body = json!({
        "command": ["su", "-l"],
        "environment": { "TERM": "xterm-256color" },
        "interactive": true,
        "wait-for-websocket": true,
        "width": size.cols,
        "height": size.rows,
    });
    let path = format!("/1.0/instances/{name}/exec");
    let Answer::Async {
        operation,
        metadata,
    } = incus
        .request(Method::POST, &path, Some(&body))
        .await
        .map_err(|err| err.message)?
    else {
        return Err("Incus didn't start a shell".into());
    };
    let fds = &metadata["metadata"]["fds"];
    let secret = |fd: &str| fds[fd].as_str().unwrap_or_default().to_owned();
    let control = incus
        .websocket(&operation, &secret("control"))
        .await
        .map_err(|err| err.message)?;
    let data = incus
        .websocket(&operation, &secret("0"))
        .await
        .map_err(|err| err.message)?;
    let (mut control, _) = control.split();
    let (mut input, mut output) = data.split();
    let send_control = |message: Value| IncusMessage::Text(message.to_string().into());
    loop {
        tokio::select! {
            message = socket.recv() => match message {
                Some(Ok(Message::Binary(bytes))) => {
                    if input.send(IncusMessage::Binary(bytes)).await.is_err() {
                        break;
                    }
                }
                Some(Ok(Message::Text(text))) => {
                    if let Ok(TerminalControl::Resize { cols, rows }) = serde_json::from_str(&text) {
                        let resize = json!({
                            "command": "window-resize",
                            "args": { "width": cols.to_string(), "height": rows.to_string() },
                        });
                        let _ = control.send(send_control(resize)).await;
                    }
                }
                Some(Ok(Message::Close(_)) | Err(_)) | None => {
                    // The page went away: hang up, so the shell doesn't stay behind.
                    let _ = control.send(send_control(json!({ "command": "signal", "signal": 1 }))).await;
                    break;
                }
                Some(Ok(_)) => {}
            },
            message = output.next() => match message {
                // Incus marks the end of the output (the shell exited) with an empty message, not by
                // closing; the operation ends once its websockets are closed.
                Some(Ok(IncusMessage::Binary(bytes))) if bytes.is_empty() => break,
                Some(Ok(IncusMessage::Text(text))) if text.is_empty() => break,
                Some(Ok(IncusMessage::Binary(bytes))) => {
                    if socket.send(Message::Binary(bytes)).await.is_err() {
                        break;
                    }
                }
                Some(Ok(IncusMessage::Text(text))) => {
                    let bytes = Bytes::copy_from_slice(text.as_bytes());
                    if socket.send(Message::Binary(bytes)).await.is_err() {
                        break;
                    }
                }
                // The shell exited.
                Some(Ok(IncusMessage::Close(_)) | Err(_)) | None => break,
                Some(Ok(_)) => {}
            },
        }
    }
    Ok(())
}

/// The VM's screen as VNC, over a websocket of binary messages (for noVNC). Refused while QEMU
/// doesn't serve it, i.e. while the VM isn't running; the same for a desktop container's proxy
/// device, which is up while the container runs, also when its desktop isn't (the connection then
/// ends at once).
async fn screen(
    _user: User,
    State(state): State<AppState>,
    Path(name): Path<String>,
    upgrade: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    let name = checked(name)?;
    // A desktop container's proxy device is up while its desktop is set up, but there's no screen
    // yet (and none of a VM or container that couldn't be made).
    if state.vms.creating.lock().unwrap().contains_key(&name) {
        return Err(ApiError::Conflict("it isn't made yet".into()));
    }
    let vnc = UnixStream::connect(state.vms.vnc_socket(&name))
        .await
        .map_err(|_| ApiError::Conflict("the screen isn't available".into()))?;
    Ok(upgrade
        .protocols(["binary"])
        .on_upgrade(move |socket| relay_vnc(socket, vnc)))
}

async fn relay_vnc(socket: WebSocket, vnc: UnixStream) {
    let (mut reader, mut writer) = vnc.into_split();
    let (mut sender, mut receiver) = socket.split();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        tokio::select! {
            message = receiver.next() => match message {
                Some(Ok(Message::Binary(bytes))) => {
                    if writer.write_all(&bytes).await.is_err() {
                        break;
                    }
                }
                Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                Some(Ok(_)) => {}
            },
            read = reader.read(&mut buffer) => match read {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let bytes = Bytes::copy_from_slice(&buffer[..n]);
                    if sender.send(Message::Binary(bytes)).await.is_err() {
                        break;
                    }
                }
            },
        }
    }
    let _ = sender.send(Message::Close(None)).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_lines_skip_blank_ones() {
        assert_eq!(last_lines("a\n\nb\n  c  \n\n", 2), "b c");
        assert_eq!(last_lines("a", 3), "a");
        assert_eq!(last_lines("", 3), "");
    }

    #[test]
    fn last_chars_keep_the_end() {
        assert_eq!(last_chars("abc", 3), "abc");
        assert_eq!(last_chars("abcdef", 3), "…def");
        assert_eq!(last_chars("árvíztűrő", 4), "…tűrő");
    }

    #[test]
    fn sizes() {
        assert_eq!(parse_size("4GiB"), Some(4 * GIB));
        assert_eq!(parse_size("500MB"), Some(500_000_000));
        assert_eq!(parse_size("1024"), Some(1024));
        assert_eq!(parse_size("4 GiB"), None);
        assert_eq!(parse_size("GiB"), None);
    }
}
