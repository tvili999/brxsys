//! The speech-to-text provider API (see `brxsys-stt-provider-api`), for other packages and for the
//! microphone test on the settings page.

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::Arc,
    time::Duration,
};

use axum::{
    Json, Router,
    extract::{
        State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    http::{HeaderMap, StatusCode},
    response::Response,
    routing::get,
};
use base64::{Engine as _, prelude::BASE64_STANDARD};
use brxsys_stt_provider_api::{
    ErrorCode, Event, LISTEN_PATH, MAX_AUDIO_BYTES, MAX_START_BYTES, MAX_VOICE_SECONDS, MIN_VOICE_LEVEL,
    MIN_VOICE_SECONDS, MODELS_PATH, Model, ModelList, Request, SAMPLE_RATE, level,
};
use futures_util::{FutureExt, StreamExt, future::BoxFuture, stream::FuturesOrdered};
use tokio::{
    sync::{OwnedSemaphorePermit, Semaphore, broadcast, mpsc},
    time::timeout,
};

use crate::{
    AppState,
    catalog::{Kind, Spec},
    cutter::{Cut, Cutter, Phrase, from_16_bit},
    error::Refused,
    one_voice::OneVoice,
    worker::{Failure, Worker},
};

/// How many phrases of one speaker may wait. With more, its audio isn't read until one is done.
const MAX_WAITING: usize = 4;
/// How many messages of one speaker may wait to be listened to for one voice. With more, no more are read.
const MAX_AHEAD: usize = 64;
/// The largest message that's read at all, in bytes. One over [`MAX_AUDIO_BYTES`] is refused with an
/// error, which needs a connection that still works; a larger one than this breaks it.
const MAX_READ_BYTES: usize = 1 << 20;
/// From this long on, in ms, what the one voice says has words.
const SENTENCE: u64 = 1_000;
/// How much silence is put before it when there were none, in samples.
const SILENCE_BEFORE: usize = SAMPLE_RATE as usize / 2;
/// How long the caller may leave what it's told unread, once the connection holds no more.
const UNREAD: Duration = Duration::from_secs(30);
/// How long the caller may take to close the connection after it was told the end.
const CLOSING: Duration = Duration::from_secs(5);

pub fn router() -> Router<AppState> {
    Router::new()
        .route(MODELS_PATH, get(models))
        .route(LISTEN_PATH, get(listen))
}

async fn models(State(state): State<AppState>) -> Json<ModelList> {
    let store = &state.store;
    let one_voice = store.voice().is_some();
    Json(ModelList {
        name: "Speech recognition".into(),
        models: store
            .specs()
            .iter()
            .filter(|spec| store.is_ready(spec))
            .filter_map(|spec| match &spec.kind {
                Kind::Recognizer { languages, .. } => Some(Model {
                    id: spec.id.into(),
                    name: spec.name.into(),
                    languages: languages.iter().map(|&code| code.into()).collect(),
                    interim: false,
                    one_voice,
                }),
                Kind::Voice { .. } => None,
            })
            .collect(),
    })
}

/// For signed-in users and for packages, as the system's proxy names them: listening keeps the
/// machine busy.
async fn listen(
    State(state): State<AppState>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Result<Response, Refused> {
    let known = ["x-brxsys-user", "x-brxsys-source-pkg"];
    if !known.iter().any(|name| headers.contains_key(*name)) {
        return Err(Refused(
            StatusCode::UNAUTHORIZED,
            "a signed-in user or a package is required".into(),
        ));
    }
    Ok(upgrade
        .max_message_size(MAX_READ_BYTES)
        .max_frame_size(MAX_READ_BYTES)
        .on_upgrade(|mut socket| async move {
            let end = match hear(&state, &mut socket).await {
                Ok(()) => None,
                Err(End::Gone) => return,
                Err(End::Error(code, message)) => Some(Event::Error { code, message }),
            };
            close(socket, end).await;
        }))
}

/// Why it stopped listening before it was told to.
enum End {
    /// The caller closed the connection, or it broke.
    Gone,
    Error(ErrorCode, String),
}

impl End {
    fn bad_request(message: &str) -> Self {
        Self::Error(ErrorCode::BadRequest, message.into())
    }

    fn failed(spec: &Spec, failure: Failure) -> Self {
        match failure {
            Failure::NotReady => Self::Error(
                ErrorCode::NotReady,
                format!(
                    "{} isn't downloaded: get it in the settings of the speech-to-text provider",
                    spec.name
                ),
            ),
            Failure::Broken(error) => Self::Error(
                ErrorCode::Failed,
                format!("{} couldn't run: {error}", spec.name),
            ),
        }
    }
}

/// Listens until the caller says to stop, and everything said until then is recognized.
async fn hear(state: &AppState, socket: &mut WebSocket) -> Result<(), End> {
    let start = next(socket, state.silent, MAX_START_BYTES).await?;
    let Request::Start { model, voice, .. } = request(&start)? else {
        return Err(End::bad_request("the first message must be a start"));
    };
    let found = state.store.find(&model).filter(|spec| spec.is_recognizer());
    let spec = found.ok_or_else(|| {
        End::Error(ErrorCode::UnknownModel, format!("there's no model {model:?}"))
    })?;
    let voice = voice.map(|voice| sample(&voice)).transpose()?;
    // Before it's looked at, so that a removal is either seen or heard of.
    let mut removals = state.worker.removals();
    if !state.store.is_ready(spec) {
        return Err(End::failed(spec, Failure::NotReady));
    }
    // One that fails because it's just being removed isn't broken.
    let failed = |failure| {
        let ready = state.store.is_ready(spec);
        End::failed(spec, if ready { failure } else { Failure::NotReady })
    };
    let _place = place(state, &state.places).await?;
    let mut ears = match voice {
        None => {
            let detector =
                (state.detector)(spec).map_err(|error| End::failed(spec, Failure::Broken(error)))?;
            Ears::All(Cutter::new(detector))
        }
        Some(voice) => {
            let model = state.store.voice().ok_or_else(|| {
                End::Error(
                    ErrorCode::NotReady,
                    "the model for listening to one voice isn't downloaded: get it in the settings of the \
                     speech-to-text provider"
                        .into(),
                )
            })?;
            Ears::One(listen_to(state, spec, model, voice, place(state, &state.voice_places).await?))
        }
    };
    let voice_model = ears.model();
    let mut loading = Some(load(&state.worker, spec));
    let mut waiting: FuturesOrdered<BoxFuture<'static, Result<Event, Failure>>> =
        FuturesOrdered::new();
    let mut stopped = false;
    while !stopped || !waiting.is_empty() || ears.is_busy() {
        let cuts = tokio::select! {
            Some(loaded) = async { Some(loading.as_mut()?.await) } => {
                loading = None;
                loaded.map_err(failed)?;
                if ears.is_ready() {
                    say(socket, &Event::Ready { one_voice: voice_model.is_some() }).await?;
                }
                continue;
            }
            heard = ears.next() => match heard {
                Heard::Ready => {
                    if loading.is_none() {
                        say(socket, &Event::Ready { one_voice: true }).await?;
                    }
                    continue;
                }
                Heard::Cuts(cuts) => cuts,
                Heard::Failed(error) => {
                    let model = voice_model.unwrap_or(spec);
                    let ready = state.store.is_ready(model);
                    let failure = if ready { Failure::Broken(error) } else { Failure::NotReady };
                    return Err(End::failed(model, failure));
                }
            },
            Some(phrase) = waiting.next() => {
                let phrase = phrase.map_err(failed)?;
                say(socket, &phrase).await?;
                continue;
            }
            removed = is_removed(&mut removals, [Some(spec), voice_model]) => {
                return Err(End::Error(
                    ErrorCode::NotReady,
                    format!("{} was removed", removed.name),
                ));
            }
            message = next(socket, state.silent, MAX_AUDIO_BYTES),
                if !stopped && waiting.len() < MAX_WAITING && ears.have_room() => match message?
            {
                Message::Binary(audio) => ears.add(samples(&audio)?),
                message => match request(&message)? {
                    Request::Stop => {
                        stopped = true;
                        ears.finish()
                    }
                    Request::Expect { ms } => {
                        ears.expect(ms);
                        continue;
                    }
                    Request::Start { .. } => return Err(End::bad_request("it was started already")),
                },
            },
        };
        for cut in cuts {
            match cut {
                Cut::Started { at } => {
                    say(socket, &Event::SpeechStarted { at }).await?;
                    // It may have been unloaded in a long silence.
                    if loading.is_none() {
                        tokio::spawn(load(&state.worker, spec));
                    }
                }
                Cut::Ended { at } => say(socket, &Event::SpeechEnded { at }).await?,
                Cut::Ignored { start, end, score } => {
                    say(socket, &Event::Ignored { start, end, score: Some(score) }).await?;
                }
                Cut::Phrase(phrase) => {
                    waiting.push_back(recognize(Arc::clone(&state.worker), spec, phrase, voice_model.is_some()));
                }
            }
        }
    }
    Ok(())
}

/// A place to be listened to. One that was just left may take a moment to be free, and who left it may be
/// the one who comes back, so it's waited for a little.
async fn place(state: &AppState, places: &Arc<Semaphore>) -> Result<OwnedSemaphorePermit, End> {
    match timeout(state.patience, Arc::clone(places).acquire_owned()).await {
        Ok(Ok(place)) => Ok(place),
        Ok(Err(_)) | Err(_) => Err(End::Error(
            ErrorCode::Busy,
            "too many are listened to already, try again later".into(),
        )),
    }
}

/// What finds the phrases in the audio.
enum Ears {
    All(Cutter),
    One(Listener),
}

/// Listens to one voice on a thread of its own, as that takes about a third of the time the audio does.
struct Listener {
    model: &'static Spec,
    /// Dropped to end it.
    audio: mpsc::Sender<Told>,
    heard: mpsc::UnboundedReceiver<Heard>,
    ready: bool,
    /// It was told to finish, and said all.
    done: bool,
}

enum Told {
    Audio(Vec<f32>),
    Expect(u32),
    Finish,
}

enum Heard {
    Ready,
    Cuts(Vec<Cut>),
    Failed(String),
}

impl Ears {
    fn model(&self) -> Option<&'static Spec> {
        match self {
            Self::All(_) => None,
            Self::One(listener) => Some(listener.model),
        }
    }

    fn is_ready(&self) -> bool {
        match self {
            Self::All(_) => true,
            Self::One(listener) => listener.ready,
        }
    }

    /// More may come of what it was told.
    fn is_busy(&self) -> bool {
        match self {
            Self::All(_) => false,
            Self::One(listener) => !listener.done,
        }
    }

    fn have_room(&self) -> bool {
        match self {
            Self::All(_) => true,
            Self::One(listener) => listener.audio.capacity() > 1,
        }
    }

    fn add(&mut self, samples: Vec<f32>) -> Vec<Cut> {
        match self {
            Self::All(cutter) => cutter.add(&samples),
            Self::One(listener) => listener.tell(Told::Audio(samples)),
        }
    }

    fn expect(&mut self, ms: u32) {
        if let Self::One(listener) = self {
            listener.tell(Told::Expect(ms));
        }
    }

    fn finish(&mut self) -> Vec<Cut> {
        match self {
            Self::All(cutter) => cutter.finish(),
            Self::One(listener) => listener.tell(Told::Finish),
        }
    }

    /// What was heard since; nothing comes when it's told at once.
    async fn next(&mut self) -> Heard {
        match self {
            Self::One(listener) if !listener.done => match listener.heard.recv().await {
                Some(heard) => {
                    listener.ready |= matches!(heard, Heard::Ready);
                    heard
                }
                None => {
                    listener.done = true;
                    Heard::Cuts(Vec::new())
                }
            },
            _ => std::future::pending().await,
        }
    }
}

impl Listener {
    /// What comes of it is told later.
    fn tell(&mut self, told: Told) -> Vec<Cut> {
        // There's room, and one that failed says so itself.
        let _ = self.audio.try_send(told);
        Vec::new()
    }
}

fn listen_to(
    state: &AppState,
    recognizer: &'static Spec,
    model: &'static Spec,
    voice: Vec<i16>,
    place: OwnedSemaphorePermit,
) -> Listener {
    let (audio, mut told) = mpsc::channel(MAX_AHEAD);
    let (say, heard) = mpsc::unbounded_channel();
    let failed = say.clone();
    let load = Arc::clone(&state.one_voice);
    let run = move || -> Result<(), String> {
        let mut ears = OneVoice::new(load(recognizer, model, &voice)?);
        drop(voice);
        let _ = say.send(Heard::Ready);
        while let Some(told) = told.blocking_recv() {
            // What still waits is for nobody any more.
            if say.is_closed() {
                return Ok(());
            }
            let cuts = match told {
                Told::Audio(samples) => ears.add(&samples)?,
                Told::Expect(ms) => {
                    ears.expect(ms);
                    Vec::new()
                }
                Told::Finish => {
                    let _ = say.send(Heard::Cuts(ears.finish()?));
                    return Ok(());
                }
            };
            // Also when nothing came of it: there's room for more now.
            if say.send(Heard::Cuts(cuts)).is_err() {
                return Ok(());
            }
        }
        Ok(())
    };
    std::thread::Builder::new()
        .name("one voice".into())
        .spawn(move || {
            // Until the thread is over, which may be a little after the connection.
            let _place = place;
            let result = catch_unwind(AssertUnwindSafe(run)).unwrap_or_else(|_| Err("it crashed".into()));
            if let Err(error) = result {
                tracing::error!(model = model.id, error, "couldn't listen to one voice");
                let _ = failed.send(Heard::Failed(error));
            }
        })
        .expect("failed to start a thread");
    Listener {
        model,
        audio,
        heard,
        ready: false,
        done: false,
    }
}

fn load(worker: &Arc<Worker>, spec: &'static Spec) -> BoxFuture<'static, Result<(), Failure>> {
    let worker = Arc::clone(worker);
    async move { worker.load(spec).await }.boxed()
}

fn recognize(
    worker: Arc<Worker>,
    spec: &'static Spec,
    phrase: Phrase,
    surely_speech: bool,
) -> BoxFuture<'static, Result<Event, Failure>> {
    async move {
        // At times a model finds nothing in a whole sentence, but does with some silence before it.
        let again = (surely_speech && phrase.end - phrase.start >= SENTENCE)
            .then(|| [&vec![0.0; SILENCE_BEFORE], &phrase.samples[..]].concat());
        let (mut text, mut took) = worker.recognize(spec, phrase.samples).await?;
        if let Some(samples) = again
            && text.is_empty()
        {
            let (found, more) = worker.recognize(spec, samples).await?;
            (text, took) = (found, took + more);
        }
        Ok(Event::Phrase {
            text,
            language: None,
            start: phrase.start,
            end: phrase.end,
            took: took.as_millis() as u64,
            last: phrase.last,
        })
    }
    .boxed()
}

/// Comes back once one of these models was removed.
async fn is_removed(
    removals: &mut broadcast::Receiver<&'static str>,
    models: [Option<&'static Spec>; 2],
) -> &'static Spec {
    loop {
        match removals.recv().await {
            Ok(id) => {
                if let Some(spec) = models.into_iter().flatten().find(|spec| spec.id == id) {
                    return spec;
                }
            }
            // More removals than it kept: this one's may be among them, and its next phrase tells.
            Err(broadcast::error::RecvError::Lagged(_)) => {}
            Err(broadcast::error::RecvError::Closed) => std::future::pending().await,
        }
    }
}

/// The next message with something in it, of at most so many bytes. The others don't make the wait for it any longer: a caller
/// that only sends those would keep its place for good.
async fn next(socket: &mut WebSocket, silent: Duration, most: usize) -> Result<Message, End> {
    let message = async {
        loop {
            match socket.recv().await {
                None | Some(Ok(Message::Close(_))) => return Err(End::Gone),
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                Some(Ok(Message::Binary(audio))) if audio.is_empty() => {}
                Some(Ok(message)) => return Ok(message),
                Some(Err(err)) => {
                    tracing::debug!(%err, "the connection of a listener broke");
                    // It's told in case it's still there, and sent what can't be read.
                    return Err(End::bad_request("a message couldn't be read, or was too large"));
                }
            }
        }
    };
    let message = timeout(silent, message)
        .await
        .map_err(|_| End::bad_request("no audio came any more"))??;
    let size = match &message {
        Message::Binary(audio) => audio.len(),
        Message::Text(text) => text.len(),
        _ => 0,
    };
    if size > most {
        return Err(End::bad_request(&format!(
            "a message may have at most {most} bytes"
        )));
    }
    Ok(message)
}

fn request(message: &Message) -> Result<Request, End> {
    let Message::Text(text) = message else {
        return Err(End::bad_request("the first message must be a start"));
    };
    serde_json::from_str(text)
        .map_err(|err| End::bad_request(&format!("that's no request of this API: {err}")))
}

fn samples(audio: &[u8]) -> Result<Vec<f32>, End> {
    let (samples, []) = audio.as_chunks::<2>() else {
        return Err(End::bad_request("the audio must be whole 16-bit samples"));
    };
    Ok(samples.iter().map(|&sample| from_16_bit(i16::from_le_bytes(sample))).collect())
}

/// The sample of a voice.
fn sample(voice: &str) -> Result<Vec<i16>, End> {
    let voice = BASE64_STANDARD
        .decode(voice)
        .map_err(|_| End::bad_request("the voice must be in Base64"))?;
    let (samples, []) = voice.as_chunks::<2>() else {
        return Err(End::bad_request("the voice must be whole 16-bit samples"));
    };
    let seconds = |seconds: u32| (seconds * SAMPLE_RATE) as usize;
    if !(seconds(MIN_VOICE_SECONDS)..=seconds(MAX_VOICE_SECONDS)).contains(&samples.len()) {
        return Err(End::bad_request(&format!(
            "the voice must be {MIN_VOICE_SECONDS} to {MAX_VOICE_SECONDS} seconds long"
        )));
    }
    let samples: Vec<i16> = samples.iter().map(|&sample| i16::from_le_bytes(sample)).collect();
    // Also because VoxLock ends the whole process on a sample that's all zeros.
    if level(samples.iter().copied()) < MIN_VOICE_LEVEL {
        return Err(End::bad_request("nothing can be heard in the voice"));
    }
    Ok(samples)
}

async fn say(socket: &mut WebSocket, event: &Event) -> Result<(), End> {
    let json = serde_json::to_string(event).expect("events are JSON");
    // One that doesn't read what it's sent would keep its place for good.
    match timeout(UNREAD, socket.send(Message::Text(json.into()))).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(_)) | Err(_) => Err(End::Gone),
    }
}

/// Closes the connection, after the error if there is one.
async fn close(mut socket: WebSocket, error: Option<Event>) {
    if let Some(error) = error
        && say(&mut socket, &error).await.is_err()
    {
        return;
    }
    if socket.send(Message::Close(None)).await.is_err() {
        return;
    }
    // The audio that's still on its way is read to its end: left unread, it would reset the
    // connection, and the caller might not get to see the error.
    let _ = timeout(CLOSING, async {
        loop {
            match socket.recv().await {
                Some(Ok(Message::Close(_))) => break,
                Some(Ok(_)) => {}
                // Nothing can be read after a message that was too large, so the caller gets the time instead.
                Some(Err(_)) | None => std::future::pending().await,
            }
        }
    })
    .await;
}
