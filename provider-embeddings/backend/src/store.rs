//! The models' files: downloading them, keeping them in the data dir and removing them.
//!
//! A model is downloaded into a folder of its own under `downloads/`, and moved to `models/<id>/`
//! only when every file is there and has the right hash. So what's under `models/` is whole, and
//! what's under `downloads/` at a start is left over from a download the last stop cut off.

use std::{
    collections::HashMap,
    ffi::CString,
    io,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use sha2::{Digest, Sha256};
use tokio::{io::AsyncWriteExt, task::AbortHandle};

use crate::catalog::{File, Spec};

pub const HUGGING_FACE: &str = "https://huggingface.co";

/// Free space a download leaves on the disk, which everything else shares.
const SPARE_SPACE: u64 = 200 * 1024 * 1024;

pub struct Store {
    dir: PathBuf,
    /// Where the repos are.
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

    pub fn status(&self, spec: &Spec) -> Status {
        match &self.states.lock().unwrap()[spec.id] {
            State::Absent(error) => Status::Absent {
                error: error.clone(),
            },
            State::Downloading { done, .. } => Status::Downloading {
                done: done.load(Ordering::Relaxed),
            },
            State::Ready => Status::Ready,
        }
    }

    pub fn is_ready(&self, spec: &Spec) -> bool {
        self.status(spec) == Status::Ready
    }

    /// Where a ready model's file is.
    pub fn file(&self, spec: &Spec, file: &File) -> PathBuf {
        self.model_dir(spec).join(file.name())
    }

    fn model_dir(&self, spec: &Spec) -> PathBuf {
        self.dir.join("models").join(spec.id)
    }

    fn is_whole(&self, spec: &Spec) -> bool {
        spec.files().iter().all(|file| {
            std::fs::metadata(self.file(spec, file)).is_ok_and(|meta| meta.len() == file.size)
        })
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
    async fn fetch(&self, spec: &Spec, attempt: u64, done: &AtomicU64) -> Result<Partial, String> {
        let size = spec.download_size();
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
        for file in spec.files() {
            self.fetch_file(spec, file, &partial.dir.join(file.name()), done)
                .await?;
        }
        Ok(partial)
    }

    async fn fetch_file(
        &self,
        spec: &Spec,
        file: &File,
        target: &Path,
        done: &AtomicU64,
    ) -> Result<(), String> {
        let url = format!(
            "{}/{}/resolve/{}/{}",
            self.base_url, spec.repo, spec.revision, file.path
        );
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
                file.name()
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
                file.name()
            ));
        }
        // On the disk before the model counts as whole. This also reports a failed last write.
        out.sync_all().await.map_err(|err| write_error(&err))
    }

    fn host(&self) -> &str {
        self.base_url
            .split_once("://")
            .map_or(self.base_url.as_str(), |(_, host)| host)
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

/// A download's folder, deleted when dropped: when the download fails, or is cancelled at any
/// point (its task is dropped).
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
