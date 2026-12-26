//! The one thread that computes, so speaking never takes more of the machine than one text at a time
//! does. Requests are answered in the order they came.
//!
//! It also owns the loaded voices: each is loaded for its first request, and unloaded when it was
//! removed or wasn't used for a while.

use std::{
    collections::VecDeque,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};

use tokio::sync::oneshot;

use crate::{
    catalog::Spec,
    engine::{Engine, Speech},
};

/// The most requests waiting.
const MAX_WAITING: usize = 32;

/// Why a request got no speech.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// Too many requests are waiting.
    Busy,
    /// The voice isn't here any more.
    NotReady,
    /// It couldn't be loaded or run, with why.
    Broken(String),
}

pub type Load = Box<dyn FnMut(&'static Spec) -> Result<Box<dyn Engine>, Failure> + Send>;

pub struct Worker {
    queue: Mutex<Queue>,
    wake: Condvar,
    /// How long an unused voice stays loaded.
    idle: Duration,
}

#[derive(Default)]
struct Queue {
    waiting: VecDeque<Job>,
    /// Voices that were removed since the worker last looked.
    removed: Vec<&'static str>,
}

struct Job {
    spec: &'static Spec,
    text: String,
    speed: f32,
    reply: oneshot::Sender<Result<Speech, Failure>>,
}

struct Loaded {
    id: &'static str,
    engine: Box<dyn Engine>,
    used: Instant,
}

enum Step {
    Speak(Job),
    /// Unload the voices that were removed (these) or unused for too long.
    Unload(Vec<&'static str>),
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
            .name("speak".into())
            .spawn(move || running.run(load))
            .expect("failed to start the worker thread");
        worker
    }

    /// Speaks the text, `speed` times as fast as usual. Dropping the future takes the request back.
    pub async fn speak(
        &self,
        spec: &'static Spec,
        text: String,
        speed: f32,
    ) -> Result<Speech, Failure> {
        let (reply, answer) = oneshot::channel();
        {
            let mut queue = self.queue.lock().unwrap();
            queue.waiting.retain(|job| !job.reply.is_closed());
            if queue.waiting.len() >= MAX_WAITING {
                return Err(Failure::Busy);
            }
            queue.waiting.push_back(Job {
                spec,
                text,
                speed,
                reply,
            });
        }
        self.wake.notify_one();
        answer
            .await
            .unwrap_or_else(|_| Err(Failure::Broken("the worker stopped".into())))
    }

    /// Refuses the waiting requests for a removed voice, stops the one that's spoken, and unloads it.
    pub fn forget(&self, spec: &Spec) {
        let mut queue = self.queue.lock().unwrap();
        let (removed, others): (VecDeque<_>, _) = std::mem::take(&mut queue.waiting)
            .into_iter()
            .partition(|job| job.spec.id == spec.id);
        queue.waiting = others;
        for job in removed {
            let _ = job.reply.send(Err(Failure::NotReady));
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
                    loaded.retain(|voice| {
                        let keep = !removed.contains(&voice.id) && voice.used.elapsed() < self.idle;
                        if !keep {
                            tracing::info!(voice = voice.id, "unloading");
                        }
                        keep
                    });
                    if loaded.len() < before {
                        give_back_memory();
                    }
                }
                Step::Speak(job) => {
                    let result = self.compute(&mut loaded, &mut load, &job);
                    let result = if self.was_removed(job.spec) {
                        Err(Failure::NotReady)
                    } else {
                        result
                    };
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
                .map(|voice| self.idle.saturating_sub(voice.used.elapsed()))
                .min();
            if !queue.removed.is_empty() || left == Some(Duration::ZERO) {
                return Step::Unload(std::mem::take(&mut queue.removed));
            }
            // Without those whose caller went away.
            queue.waiting.retain(|job| !job.reply.is_closed());
            if let Some(job) = queue.waiting.pop_front() {
                return Step::Speak(job);
            }
            queue = match left {
                Some(left) => self.wake.wait_timeout(queue, left).unwrap().0,
                None => self.wake.wait(queue).unwrap(),
            };
        }
    }

    /// Since the request that's being answered was taken.
    fn was_removed(&self, spec: &Spec) -> bool {
        self.queue.lock().unwrap().removed.contains(&spec.id)
    }

    /// Speaks the request's text, loading the voice if it isn't. A panic in there costs the request
    /// and the loaded voice, not the worker.
    fn compute(
        &self,
        loaded: &mut Vec<Loaded>,
        load: &mut Load,
        job: &Job,
    ) -> Result<Speech, Failure> {
        let id = job.spec.id;
        let wanted = || !job.reply.is_closed() && !self.was_removed(job.spec);
        let result = catch_unwind(AssertUnwindSafe(|| {
            let index = match loaded.iter().position(|voice| voice.id == id) {
                Some(index) => index,
                None => {
                    let start = Instant::now();
                    let engine = load(job.spec)?;
                    tracing::info!(voice = id, took = ?start.elapsed(), "loaded");
                    loaded.push(Loaded {
                        id,
                        engine,
                        used: Instant::now(),
                    });
                    loaded.len() - 1
                }
            };
            let voice = &mut loaded[index];
            let speech = voice
                .engine
                .speak(&job.text, job.speed, &wanted)
                .map_err(Failure::Broken);
            voice.used = Instant::now();
            speech
        }))
        .unwrap_or_else(|_| {
            loaded.retain(|voice| voice.id != id);
            Err(Failure::Broken("it crashed".into()))
        });
        if let Err(Failure::Broken(error)) = &result {
            tracing::error!(voice = id, error, "couldn't speak");
        }
        result
    }
}

/// glibc keeps freed memory for itself unless told otherwise.
fn give_back_memory() {
    #[cfg(target_env = "gnu")]
    // SAFETY: it only touches the allocator's own free memory.
    unsafe {
        libc::malloc_trim(0);
    }
}
