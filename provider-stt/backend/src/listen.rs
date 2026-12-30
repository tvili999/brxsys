//! The speech-to-text provider API (see `brxsys-stt-provider-api`), for other packages and for the
//! microphone test on the settings page.

use std::{sync::Arc, time::Duration};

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
use brxsys_stt_provider_api::{
    ErrorCode, Event, LISTEN_PATH, MAX_AUDIO_BYTES, MODELS_PATH, Model, ModelList, Request,
};
use futures_util::{FutureExt, StreamExt, future::BoxFuture, stream::FuturesOrdered};
use tokio::{sync::broadcast, time::timeout};

use crate::{
    AppState,
    catalog::Spec,
    cutter::{Cut, Cutter, Phrase},
    error::Refused,
    worker::{Failure, Worker},
};

/// How many phrases of one speaker may wait. With more, its audio isn't read until one is done.
const MAX_WAITING: usize = 4;
/// The largest message that's read at all, in bytes. One over [`MAX_AUDIO_BYTES`] is refused with an
/// error, which needs a connection that still works; a larger one than this breaks it.
const MAX_READ_BYTES: usize = 1 << 20;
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
    Json(ModelList {
        name: "Speech recognition".into(),
        models: store
            .specs()
            .iter()
            .filter(|spec| store.is_ready(spec))
            .map(|spec| Model {
                id: spec.id.into(),
                name: spec.name.into(),
                languages: spec.languages.iter().map(|&code| code.into()).collect(),
                interim: false,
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
    let Request::Start { model, .. } = request(&next(socket, state.silent).await?)? else {
        return Err(End::bad_request("the first message must be a start"));
    };
    let spec = state.store.find(&model).ok_or_else(|| {
        End::Error(ErrorCode::UnknownModel, format!("there's no model {model:?}"))
    })?;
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
    let _place = state.places.try_acquire().map_err(|_| {
        End::Error(
            ErrorCode::Busy,
            "too many are listened to already, try again later".into(),
        )
    })?;
    let detector =
        (state.detector)(spec).map_err(|error| End::failed(spec, Failure::Broken(error)))?;
    let mut cutter = Cutter::new(detector);
    let mut loading = Some(load(&state.worker, spec));
    let mut waiting: FuturesOrdered<BoxFuture<'static, Result<Event, Failure>>> =
        FuturesOrdered::new();
    let mut stopped = false;
    while !stopped || !waiting.is_empty() {
        let cuts = tokio::select! {
            Some(loaded) = async { Some(loading.as_mut()?.await) } => {
                loading = None;
                loaded.map_err(failed)?;
                say(socket, &Event::Ready).await?;
                continue;
            }
            Some(phrase) = waiting.next() => {
                let phrase = phrase.map_err(failed)?;
                say(socket, &phrase).await?;
                continue;
            }
            () = is_removed(&mut removals, spec) => {
                return Err(End::Error(
                    ErrorCode::NotReady,
                    format!("{} was removed", spec.name),
                ));
            }
            message = next(socket, state.silent), if !stopped && waiting.len() < MAX_WAITING => match message? {
                Message::Binary(audio) => cutter.add(&samples(&audio)?),
                message => match request(&message)? {
                    Request::Stop => {
                        stopped = true;
                        cutter.finish()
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
                Cut::Phrase(phrase) => {
                    waiting.push_back(recognize(Arc::clone(&state.worker), spec, phrase));
                }
            }
        }
    }
    Ok(())
}

fn load(worker: &Arc<Worker>, spec: &'static Spec) -> BoxFuture<'static, Result<(), Failure>> {
    let worker = Arc::clone(worker);
    async move { worker.load(spec).await }.boxed()
}

fn recognize(
    worker: Arc<Worker>,
    spec: &'static Spec,
    phrase: Phrase,
) -> BoxFuture<'static, Result<Event, Failure>> {
    async move {
        let (text, took) = worker.recognize(spec, phrase.samples).await?;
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

/// Comes back once the model was removed.
async fn is_removed(removals: &mut broadcast::Receiver<&'static str>, spec: &Spec) {
    loop {
        match removals.recv().await {
            Ok(id) if id == spec.id => return,
            Ok(_) => {}
            // More removals than it kept: this one's may be among them, and its next phrase tells.
            Err(broadcast::error::RecvError::Lagged(_)) => {}
            Err(broadcast::error::RecvError::Closed) => std::future::pending().await,
        }
    }
}

/// The next message with something in it. The others don't make the wait for it any longer: a caller
/// that only sends those would keep its place for good.
async fn next(socket: &mut WebSocket, silent: Duration) -> Result<Message, End> {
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
    if size > MAX_AUDIO_BYTES {
        return Err(End::bad_request(&format!(
            "a message may have at most {MAX_AUDIO_BYTES} bytes"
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
    Ok(samples
        .iter()
        .map(|&sample| f32::from(i16::from_le_bytes(sample)) / 32_768.0)
        .collect())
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
        while let Some(Ok(_)) = socket.recv().await {}
    })
    .await;
}
