//! The one thread that computes, so indexing never takes more of the machine than one text at a
//! time does.
//!
//! Requests wait in two queues, and before each text the worker takes the first query, or else the
//! first passages: a query waits for one text at most, also while a long request is computed.
//! Texts are run one by one rather than in batches. A batch isn't quicker on a CPU, takes more
//! memory, and changes the vectors a little: the models' quantization scales with the whole batch.
//!
//! It also owns the loaded models: each is loaded for its first request, and unloaded when it was
//! removed or wasn't used for a while.

use std::{
    collections::VecDeque,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

use brxsys_embedding_provider_api::Kind;
use tokio::sync::oneshot;

use crate::{catalog::Spec, engine::Engine};

/// The most requests waiting, of queries and of passages each.
const MAX_WAITING: usize = 32;

/// Why a request got no vectors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// Too many requests are waiting.
    Busy,
    /// The model isn't here any more.
    NotReady,
    /// It couldn't be loaded or run, with why.
    Broken(String),
}

type Vectors = Vec<Vec<f32>>;
pub type Load = Box<dyn FnMut(&'static Spec) -> Result<Box<dyn Engine>, Failure> + Send>;

pub struct Worker {
    queue: Mutex<Queue>,
    wake: Condvar,
    /// How long an unused model stays loaded.
    idle: Duration,
}

#[derive(Default)]
struct Queue {
    queries: VecDeque<Job>,
    passages: VecDeque<Job>,
    /// Models that were removed since the worker last looked.
    removed: Vec<&'static str>,
}

struct Job {
    spec: &'static Spec,
    kind: Kind,
    texts: Vec<String>,
    /// Of the first texts, as far as it got.
    vectors: Vectors,
    reply: oneshot::Sender<Result<Vectors, Failure>>,
}

struct Loaded {
    id: &'static str,
    engine: Box<dyn Engine>,
    used: Instant,
}

enum Step {
    Compute(Job),
    /// Unload the models that were removed (these) or unused for too long.
    Unload(Vec<&'static str>),
}

impl Queue {
    fn of(&mut self, kind: Kind) -> &mut VecDeque<Job> {
        match kind {
            Kind::Query => &mut self.queries,
            Kind::Passage => &mut self.passages,
        }
    }

    /// The next request, without those whose caller went away.
    fn next(&mut self) -> Option<Job> {
        std::iter::from_fn(|| {
            self.queries
                .pop_front()
                .or_else(|| self.passages.pop_front())
        })
        .find(|job| !job.reply.is_closed())
    }
}

impl Worker {
    pub fn start(idle: Duration, load: Load) -> Arc<Self> {
        let worker = Arc::new(Self {
            queue: Mutex::default(),
            wake: Condvar::new(),
            idle,
        });
        let running = Arc::clone(&worker);
        std::thread::Builder::new()
            .name("embed".into())
            .spawn(move || running.run(load))
            .expect("failed to start the worker thread");
        worker
    }

    /// The texts' vectors, in order. Dropping the future takes the request back.
    pub async fn embed(
        &self,
        spec: &'static Spec,
        kind: Kind,
        texts: Vec<String>,
    ) -> Result<Vectors, Failure> {
        let (reply, answer) = oneshot::channel();
        {
            let mut queue = self.queue.lock().unwrap();
            let waiting = queue.of(kind);
            waiting.retain(|job| !job.reply.is_closed());
            if waiting.len() >= MAX_WAITING {
                return Err(Failure::Busy);
            }
            waiting.push_back(Job {
                spec,
                kind,
                vectors: Vec::with_capacity(texts.len()),
                texts,
                reply,
            });
        }
        self.wake.notify_one();
        answer
            .await
            .unwrap_or_else(|_| Err(Failure::Broken("the worker stopped".into())))
    }

    /// Refuses the waiting requests for a removed model, and unloads it.
    pub fn forget(&self, spec: &Spec) {
        let mut queue = self.queue.lock().unwrap();
        for kind in [Kind::Query, Kind::Passage] {
            let (removed, others): (VecDeque<_>, _) = std::mem::take(queue.of(kind))
                .into_iter()
                .partition(|job| job.spec.id == spec.id);
            *queue.of(kind) = others;
            for job in removed {
                let _ = job.reply.send(Err(Failure::NotReady));
            }
        }
        queue.removed.push(spec.id);
        drop(queue);
        self.wake.notify_one();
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
                Step::Compute(job) => {
                    let result = compute(&mut loaded, &mut load, &job);
                    self.finish(job, result);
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
            if let Some(job) = queue.next() {
                return Step::Compute(job);
            }
            queue = match left {
                Some(left) => self.wake.wait_timeout(queue, left).unwrap().0,
                None => self.wake.wait(queue).unwrap(),
            };
        }
    }

    /// Answers the request if that was its last text or it failed, or puts it back.
    fn finish(&self, mut job: Job, result: Result<Vec<f32>, Failure>) {
        let mut queue = self.queue.lock().unwrap();
        let result = if queue.removed.contains(&job.spec.id) {
            Err(Failure::NotReady)
        } else {
            result
        };
        let answer = match result {
            Ok(vector) => {
                job.vectors.push(vector);
                if job.vectors.len() < job.texts.len() {
                    queue.of(job.kind).push_front(job);
                    return;
                }
                Ok(job.vectors)
            }
            Err(failure) => Err(failure),
        };
        let _ = job.reply.send(answer);
    }
}

/// The vector of the request's next text, loading the model if it isn't. A panic in there costs
/// the request and the loaded model, not the worker.
fn compute(loaded: &mut Vec<Loaded>, load: &mut Load, job: &Job) -> Result<Vec<f32>, Failure> {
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
        let vector = model
            .engine
            .embed(job.kind, &job.texts[job.vectors.len()])
            .map_err(Failure::Broken);
        model.used = Instant::now();
        vector
    }))
    .unwrap_or_else(|_| {
        loaded.retain(|model| model.id != id);
        Err(Failure::Broken("it crashed".into()))
    });
    if let Err(Failure::Broken(error)) = &result {
        tracing::error!(model = id, error, "couldn't embed");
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
