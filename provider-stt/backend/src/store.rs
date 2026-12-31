//! The models' files: downloading them, keeping them in the data dir and removing them.
//!
//! A model is downloaded into a folder of its own under `downloads/`, unpacked there once it has the
//! right hash, and moved to `models/<id>/` only when every file is there. So what's under `models/`
//! is whole, and what's under `downloads/` at a start is left over from a download the last stop cut
//! off.

use std::{
    collections::HashMap,
    ffi::CString,
    io::{self, Read},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use bzip2::read::BzDecoder;
use sha2::{Digest, Sha256};
use tokio::{io::AsyncWriteExt, task::AbortHandle};

use crate::catalog::{Download, Spec};

/// Where the releases are, each with its files under its tag.
pub const RELEASES: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download";

/// Free space a download leaves on the disk, which everything else shares.
const SPARE_SPACE: u64 = 200 * 1024 * 1024;

pub struct Store {
    dir: PathBuf,
    /// Where the releases are.
    base_url: String,
    client: reqwest::Client,
    specs: &'static [Spec],
    states: Mutex<HashMap<&'static str, State>>,
    attempts: AtomicU64,
}

enum State {
    /// Not here, with why the last download failed.
    Absent(Option<String>),
    Downloading {
        attempt: u64,
        done: Arc<AtomicU64>,
        task: AbortHandle,
    },
    Ready,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Absent { error: Option<String> },
    Downloading { done: u64 },
    /// All of it is here, and is being unpacked.
    Unpacking,
    Ready,
}

/// Why a model wasn't removed.
pub enum NotRemoved {
    /// It isn't here yet: its download is what can be cancelled.
    Downloading,
    /// Some of its files may be left, but it doesn't count as ready any more.
    Files(io::Error),
}

impl Store {
    pub fn open(dir: &Path, base_url: &str, specs: &'static [Spec]) -> io::Result<Arc<Self>> {
        let downloads = dir.join("downloads");
        std::fs::create_dir_all(&downloads)?;
        std::fs::create_dir_all(dir.join("models"))?;
        let mut interrupted = Vec::new();
        for entry in std::fs::read_dir(&downloads)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            interrupted.extend(name.rsplit_once('.').map(|(id, _)| id.to_owned()));
            std::fs::remove_dir_all(entry.path())?;
        }

        let store = Self {
            dir: dir.to_owned(),
            base_url: base_url.trim_end_matches('/').to_owned(),
            client: reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(15))
                // Between two pieces, not for the whole file.
                .read_timeout(Duration::from_secs(30))
                .build()
                .expect("the client's settings are valid"),
            specs,
            states: Mutex::default(),
            attempts: AtomicU64::new(0),
        };
        let mut states = HashMap::new();
        for spec in specs {
            let state = if store.is_whole(spec) {
                State::Ready
            } else {
                // Half removed, at most.
                remove_dir(&store.model_dir(spec))?;
                State::Absent(
                    interrupted
                        .iter()
                        .any(|id| id == spec.id)
                        .then(|| "The download was interrupted by a restart.".into()),
                )
            };
            states.insert(spec.id, state);
        }
        *store.states.lock().unwrap() = states;
        Ok(Arc::new(store))
    }

    pub fn specs(&self) -> &'static [Spec] {
        self.specs
    }

    pub fn find(&self, id: &str) -> Option<&'static Spec> {
        self.specs.iter().find(|spec| spec.id == id)
    }

    /// What listening to one voice needs, once it's here.
    pub fn voice(&self) -> Option<&'static Spec> {
        self.specs.iter().find(|spec| !spec.is_recognizer() && self.is_ready(spec))
    }

    pub fn status(&self, spec: &Spec) -> Status {
        match &self.states.lock().unwrap()[spec.id] {
            State::Absent(error) => Status::Absent {
                error: error.clone(),
            },
            State::Downloading { done, .. } => match done.load(Ordering::Relaxed) {
                done if done >= spec.download_size() => Status::Unpacking,
                done => Status::Downloading { done },
            },
            State::Ready => Status::Ready,
        }
    }

    pub fn is_ready(&self, spec: &Spec) -> bool {
        self.status(spec) == Status::Ready
    }

    /// Where a ready model's file is.
    pub fn file(&self, spec: &Spec, name: &str) -> PathBuf {
        self.model_dir(spec).join(name)
    }

    fn model_dir(&self, spec: &Spec) -> PathBuf {
        self.dir.join("models").join(spec.id)
    }

    fn is_whole(&self, spec: &Spec) -> bool {
        let is_whole = |name: &str, size: u64| {
            std::fs::metadata(self.file(spec, name)).is_ok_and(|meta| meta.len() == size)
        };
        spec.files().iter().all(|file| is_whole(file.name, file.size))
            && is_whole(spec.single.name, spec.single.size)
    }

    /// Starts downloading in the background, unless the model is here or on its way.
    pub fn download(self: &Arc<Self>, spec: &'static Spec) {
        let mut states = self.states.lock().unwrap();
        if !matches!(states[spec.id], State::Absent(_)) {
            return;
        }
        let attempt = self.attempts.fetch_add(1, Ordering::Relaxed);
        let done = Arc::new(AtomicU64::new(0));
        tracing::info!(model = spec.id, "downloading");
        let task = tokio::spawn(Arc::clone(self).run(spec, attempt, Arc::clone(&done)));
        let state = State::Downloading {
            attempt,
            done,
            task: task.abort_handle(),
        };
        states.insert(spec.id, state);
    }

    async fn run(self: Arc<Self>, spec: &'static Spec, attempt: u64, done: Arc<AtomicU64>) {
        let fetched = self.fetch(spec, attempt, &done).await;
        let mut states = self.states.lock().unwrap();
        // Cancelled just now: what was fetched is dropped, and deleted with it.
        if !matches!(states[spec.id], State::Downloading { attempt: current, .. } if current == attempt)
        {
            return;
        }
        let kept = fetched.and_then(|partial| {
            partial
                .keep(&self.model_dir(spec))
                .map_err(|err| write_error(&err))
        });
        let state = match kept {
            Ok(()) => {
                tracing::info!(model = spec.id, "downloaded");
                State::Ready
            }
            Err(error) => {
                tracing::warn!(model = spec.id, error, "couldn't download");
                State::Absent(Some(error))
            }
        };
        states.insert(spec.id, state);
    }

    /// Stops a download. Its files go with its task.
    pub fn cancel(&self, spec: &Spec) {
        let mut states = self.states.lock().unwrap();
        if let State::Downloading { task, .. } = &states[spec.id] {
            task.abort();
            tracing::info!(model = spec.id, "download cancelled");
            states.insert(spec.id, State::Absent(None));
        }
    }

    /// Deletes a ready model. The worker must forget it after.
    pub fn remove(&self, spec: &Spec) -> Result<(), NotRemoved> {
        let mut states = self.states.lock().unwrap();
        match states[spec.id] {
            State::Absent(_) => {}
            State::Downloading { .. } => return Err(NotRemoved::Downloading),
            State::Ready => {
                // Whatever happens, it isn't whole any more.
                states.insert(spec.id, State::Absent(None));
                remove_dir(&self.model_dir(spec)).map_err(NotRemoved::Files)?;
                tracing::info!(model = spec.id, "removed");
            }
        }
        Ok(())
    }

    /// Downloads and checks every file. An error is a message for people.
    async fn fetch(
        &self,
        spec: &'static Spec,
        attempt: u64,
        done: &AtomicU64,
    ) -> Result<Partial, String> {
        // The archive is only deleted once it's unpacked.
        let size = spec.archive.size + spec.unpacked_size();
        let free = free_space(&self.dir).map_err(|err| write_error(&err))?;
        if free < size.saturating_add(SPARE_SPACE) {
            return Err(format!(
                "There isn't enough disk space: the model needs {} MB, with {} MB left free for everything else, and only {} MB is free.",
                size.div_ceil(1024 * 1024),
                SPARE_SPACE / (1024 * 1024),
                free / (1024 * 1024),
            ));
        }
        let partial = Partial::create(
            self.dir
                .join("downloads")
                .join(format!("{}.{attempt}", spec.id)),
        )
        .map_err(|err| write_error(&err))?;
        for file in [&spec.single, &spec.archive] {
            self.fetch_file(file, &partial.dir.join(file.name), done)
                .await?;
        }
        // Dropped with this task when the download is cancelled, which a blocking one isn't by itself.
        let cancelled = CancelOnDrop::default();
        let is_cancelled = Arc::clone(&cancelled.0);
        tokio::task::spawn_blocking(move || {
            unpack(spec, &partial.dir, is_cancelled)
                .map(|()| partial)
                .map_err(|err| write_error(&err))
        })
        .await
        .map_err(|err| format!("Couldn't unpack the model: {err}."))?
    }

    async fn fetch_file(
        &self,
        file: &Download,
        target: &Path,
        done: &AtomicU64,
    ) -> Result<(), String> {
        let url = format!("{}/{}/{}", self.base_url, file.release, file.name);
        let mut response = self
            .client
            .get(&url)
            .send()
            .await
            .map_err(|err| self.network_error(&err))?;
        if !response.status().is_success() {
            return Err(format!(
                "{} answered {} for {}.",
                self.host(),
                response.status(),
                file.name
            ));
        }

        let mut out = tokio::fs::File::create(target)
            .await
            .map_err(|err| write_error(&err))?;
        let mut hash = Sha256::new();
        let mut size = 0;
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|err| self.network_error(&err))?
        {
            size += chunk.len() as u64;
            if size > file.size {
                break;
            }
            hash.update(&chunk);
            out.write_all(&chunk)
                .await
                .map_err(|err| write_error(&err))?;
            done.fetch_add(chunk.len() as u64, Ordering::Relaxed);
        }
        if size != file.size || hex(&hash.finalize()) != file.sha256 {
            return Err(format!(
                "{} isn't the expected file: its size or hash differs. Nothing was kept.",
                file.name
            ));
        }
        // On the disk before the model counts as whole. This also reports a failed last write.
        out.sync_all().await.map_err(|err| write_error(&err))
    }

    fn host(&self) -> &str {
        let url = self.base_url.as_str();
        let host = url.split_once("://").map_or(url, |(_, rest)| rest);
        host.split('/').next().unwrap_or(host)
    }

    fn network_error(&self, err: &reqwest::Error) -> String {
        // The innermost error says what happened, e.g. that the name couldn't be resolved.
        let mut cause: &dyn std::error::Error = err;
        while let Some(source) = cause.source() {
            cause = source;
        }
        if err.is_connect() {
            format!("Couldn't connect to {}: {cause}.", self.host())
        } else if err.is_timeout() {
            format!("{} stopped answering.", self.host())
        } else {
            format!("The connection to {} broke: {cause}.", self.host())
        }
    }
}

#[derive(Default)]
struct CancelOnDrop(Arc<AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Fails once it's cancelled.
struct Cancellable<R> {
    inner: R,
    cancelled: Arc<AtomicBool>,
}

impl<R: Read> Read for Cancellable<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.cancelled.load(Ordering::Relaxed) {
            return Err(io::Error::other("it was cancelled"));
        }
        self.inner.read(buffer)
    }
}

/// Takes the model's files out of its archive, and deletes that.
fn unpack(spec: &Spec, dir: &Path, cancelled: Arc<AtomicBool>) -> io::Result<()> {
    let path = dir.join(spec.archive.name);
    let archive = Cancellable {
        inner: std::fs::File::open(&path)?,
        cancelled,
    };
    let mut archive = tar::Archive::new(BzDecoder::new(io::BufReader::new(archive)));
    let mut missing = spec.files();
    for entry in archive.entries()? {
        let mut entry = entry?;
        // They're all in one folder.
        let name = entry.path()?.file_name().map(ToOwned::to_owned);
        let is_file = entry.header().entry_type().is_file();
        let Some(at) = missing
            .iter()
            .position(|file| is_file && name.as_deref() == Some(file.name.as_ref()))
        else {
            continue;
        };
        let file = missing.swap_remove(at);
        let mut out = std::fs::File::create(dir.join(file.name))?;
        let size = io::copy(&mut entry, &mut out)?;
        if size != file.size {
            return Err(io::Error::other(format!("{} has the wrong size", file.name)));
        }
        // On the disk before the model counts as whole.
        out.sync_all()?;
    }
    if let Some(file) = missing.first() {
        return Err(io::Error::other(format!("{} isn't in the archive", file.name)));
    }
    std::fs::remove_file(&path)
}

/// A download's folder, deleted when dropped: when the download fails, or is cancelled at any
/// point (its task is dropped, and the unpacking stops).
struct Partial {
    dir: PathBuf,
    kept: bool,
}

impl Partial {
    fn create(dir: PathBuf) -> io::Result<Self> {
        std::fs::create_dir(&dir)?;
        Ok(Self { dir, kept: false })
    }

    fn keep(mut self, target: &Path) -> io::Result<()> {
        remove_dir(target)?;
        std::fs::rename(&self.dir, target)?;
        self.kept = true;
        Ok(())
    }
}

impl Drop for Partial {
    fn drop(&mut self) {
        if !self.kept
            && let Err(err) = std::fs::remove_dir_all(&self.dir)
        {
            tracing::error!(%err, dir = %self.dir.display(), "couldn't delete an unfinished download");
        }
    }
}

fn remove_dir(dir: &Path) -> io::Result<()> {
    match std::fs::remove_dir_all(dir) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

fn write_error(err: &io::Error) -> String {
    match err.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => {
            "The disk is full. Nothing was kept.".into()
        }
        _ => format!("Couldn't write the model's files: {err}."),
    }
}

/// What this user may still write on the disk `dir` is on, in bytes.
fn free_space(dir: &Path) -> io::Result<u64> {
    let path = CString::new(dir.as_os_str().as_bytes())?;
    let mut stat = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: `path` ends with a NUL, and statvfs fills `stat` when it returns 0.
    let stat = unsafe {
        if libc::statvfs(path.as_ptr(), stat.as_mut_ptr()) != 0 {
            return Err(io::Error::last_os_error());
        }
        stat.assume_init()
    };
    Ok(stat.f_bavail.saturating_mul(stat.f_frsize))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
