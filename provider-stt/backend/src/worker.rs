//! The one thread that recognizes, so listening never takes more of the machine than one phrase at a
//! time does: the phrases of all who are listened to wait in one queue.
//!
//! It also owns the loaded models: each is loaded when it's first wanted, and unloaded when it was
//! removed or wasn't used for a while.

use std::{
    collections::VecDeque,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

use tokio::sync::{broadcast, oneshot};

use crate::{catalog::Spec, engine::Engine};

/// Why there's no text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The model isn't here any more.
    NotReady,
    /// It couldn't be loaded or run, with why.
    Broken(String),
}

/// A phrase's text, and how long recognizing it took.
pub type Recognized = (String, Duration);
pub type Load = Box<dyn FnMut(&'static Spec) -> Result<Box<dyn Engine>, Failure> + Send>;

pub struct Worker {
    queue: Mutex<Queue>,
    wake: Condvar,
    /// How long an unused model stays loaded.
    idle: Duration,
    /// The ids of the models as they're removed.
    removed: broadcast::Sender<&'static str>,
}

#[derive(Default)]
struct Queue {
    jobs: VecDeque<Job>,
    /// Models that were removed since the worker last looked.
    removed: Vec<&'static str>,
}

struct Job {
    spec: &'static Spec,
    /// Without any, the model is only loaded.
    samples: Vec<f32>,
    reply: oneshot::Sender<Result<Recognized, Failure>>,
}

struct Loaded {
    id: &'static str,
    engine: Box<dyn Engine>,
    used: Instant,
}

enum Step {
    Run(Job),
    /// Unload the models that were removed (these) or unused for too long.
    Unload(Vec<&'static str>),
}

impl Worker {
    pub fn start(idle: Duration, load: Load) -> Arc<Self> {
        let worker = Arc::new(Self {
            queue: Mutex::default(),
            wake: Condvar::new(),
            idle,
            removed: broadcast::Sender::new(16),
        });
        let running = Arc::clone(&worker);
        std::thread::Builder::new()
            .name("recognize".into())
            .spawn(move || running.run(load))
            .expect("failed to start the worker thread");
        worker
    }

    /// Loads the model, unless it is. Its time counts as used from then on.
    pub async fn load(&self, spec: &'static Spec) -> Result<(), Failure> {
        self.recognize(spec, Vec::new()).await.map(|_| ())
    }

    /// The phrase's text. Dropping the future takes it back, unless its turn has come.
    pub async fn recognize(
        &self,
        spec: &'static Spec,
        samples: Vec<f32>,
    ) -> Result<Recognized, Failure> {
        let (reply, answer) = oneshot::channel();
        {
            let mut queue = self.queue.lock().unwrap();
            // The sound of callers that went away doesn't pile up while a long phrase is recognized.
            queue.jobs.retain(|job| !job.reply.is_closed());
            queue.jobs.push_back(Job {
                spec,
                samples,
                reply,
            });
        }
        self.wake.notify_one();
        answer
            .await
            .unwrap_or_else(|_| Err(Failure::Broken("the worker stopped".into())))
    }

    /// Hears of the models that are removed from now on.
    pub fn removals(&self) -> broadcast::Receiver<&'static str> {
        self.removed.subscribe()
    }

    /// Refuses the waiting phrases for a removed model, and unloads it.
    pub fn forget(&self, spec: &Spec) {
        let mut queue = self.queue.lock().unwrap();
        let (removed, others): (VecDeque<_>, _) = std::mem::take(&mut queue.jobs)
            .into_iter()
            .partition(|job| job.spec.id == spec.id);
        queue.jobs = others;
        for job in removed {
            let _ = job.reply.send(Err(Failure::NotReady));
        }
        queue.removed.push(spec.id);
        drop(queue);
        self.wake.notify_one();
        let _ = self.removed.send(spec.id);
    }

    fn run(&self, mut load: Load) {
        let mut loaded: Vec<Loaded> = Vec::new();
        loop {
            match self.next_step(&loaded) {
                Step::Unload(removed) => {
                    let before = loaded.len();
                    loaded.retain(|model| {
                        let keep = !removed.contains(&model.id) && model.used.elapsed() < self.idle;
                        if !keep {
                            tracing::info!(model = model.id, "unloading");
                        }
                        keep
                    });
                    if loaded.len() < before {
                        give_back_memory();
                    }
                }
                Step::Run(job) => {
                    let mut result = recognize(&mut loaded, &mut load, &job);
                    if self.queue.lock().unwrap().removed.contains(&job.spec.id) {
                        result = Err(Failure::NotReady);
                    }
                    let _ = job.reply.send(result);
                }
            }
        }
    }

    /// Waits until there's something to do.
    fn next_step(&self, loaded: &[Loaded]) -> Step {
        let mut queue = self.queue.lock().unwrap();
        loop {
            let left = loaded
                .iter()
                .map(|model| self.idle.saturating_sub(model.used.elapsed()))
                .min();
            if !queue.removed.is_empty() || left == Some(Duration::ZERO) {
                return Step::Unload(std::mem::take(&mut queue.removed));
            }
            // Not for callers that went away.
            while let Some(job) = queue.jobs.pop_front() {
                if !job.reply.is_closed() {
                    return Step::Run(job);
                }
            }
            queue = match left {
                Some(left) => self.wake.wait_timeout(queue, left).unwrap().0,
                None => self.wake.wait(queue).unwrap(),
            };
        }
    }
}

/// The phrase's text, loading the model if it isn't. A panic in there costs the phrase and the
/// loaded model, not the worker.
fn recognize(loaded: &mut Vec<Loaded>, load: &mut Load, job: &Job) -> Result<Recognized, Failure> {
    let id = job.spec.id;
    let result = catch_unwind(AssertUnwindSafe(|| {
        let index = match loaded.iter().position(|model| model.id == id) {
            Some(index) => index,
            None => {
                let start = Instant::now();
                let engine = load(job.spec)?;
                tracing::info!(model = id, took = ?start.elapsed(), "loaded");
                loaded.push(Loaded {
                    id,
                    engine,
                    used: Instant::now(),
                });
                loaded.len() - 1
            }
        };
        let model = &mut loaded[index];
        let start = Instant::now();
        let text = match job.samples.is_empty() {
            true => Ok(String::new()),
            false => model.engine.recognize(&job.samples).map_err(Failure::Broken),
        };
        model.used = Instant::now();
        text.map(|text| (text, start.elapsed()))
    }))
    .unwrap_or_else(|_| {
        loaded.retain(|model| model.id != id);
        Err(Failure::Broken("it crashed".into()))
    });
    if let Err(Failure::Broken(error)) = &result {
        tracing::error!(model = id, error, "couldn't recognize");
    }
    result
}

/// glibc keeps freed memory for itself unless told otherwise.
fn give_back_memory() {
    #[cfg(target_env = "gnu")]
    // SAFETY: it only touches the allocator's own free memory.
    unsafe {
        libc::malloc_trim(0);
    }
}
