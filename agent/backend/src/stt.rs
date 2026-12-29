//! Speech-to-text providers: packages (or dev tunnels) with the `brxsys.stt-provider` label, called
//! through the system's proxy (see `brxsys-stt-provider-api`). The settings say which model listens
//! to the voice panel, or that the browser does.
//!
//! The page sends the audio here, and it's passed on to the chosen provider: only packages may call
//! each other, and the page needn't know who listens. It's neither kept nor logged, and neither is
//! what's understood. The chosen provider is never replaced by another, or by the browser: that
//! would change where the audio goes.
//!
//! A user who recorded their voice (see `own_voice.rs`) is listened to alone, by a model that can do
//! that, unless the page asks for everyone. The page never has the recording: it's added here.

use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use axum::{
    Json, Router,
    extract::{
        Query, State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    response::Response,
    routing::get,
};
use base64::{Engine, prelude::BASE64_STANDARD};
use brxsys_stt_provider_api::{
    ErrorCode, Event, LABEL, LISTEN_PATH, MAX_AUDIO_BYTES, MODELS_PATH, Model, ModelList, Request,
    SILENT_SECONDS, VERSION,
};
use futures_util::{SinkExt, StreamExt, future::join_all};
use reqwest::header::AUTHORIZATION;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tokio::{net::TcpStream, time::timeout};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{self, client::IntoClientRequest},
};

use crate::{
    AppState,
    error::ApiError,
    own_voice,
    settings::{self, Recognizer},
    system_api::SystemApi,
    user::User,
};

/// How long a provider gets to list its models.
const LIST_TIMEOUT: Duration = Duration::from_secs(5);
/// How long it gets to take a connection.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// How often it's looked whether the settings still choose the model that listens.
const CHECK_CHOICE: Duration = Duration::from_secs(1);
/// The largest message that's read at all, in bytes. One over [`MAX_AUDIO_BYTES`] is refused with an
/// error, which needs a connection that still works; a larger one than this breaks it.
const MAX_READ_BYTES: usize = 1 << 20;
/// How long the page may take to close the connection after it was told the end.
const CLOSING: Duration = Duration::from_secs(5);

#[derive(Serialize)]
pub struct Provider {
    /// The package's name.
    pub id: String,
    pub name: String,
    /// A dev tunnel rather than an installed package.
    pub dev: bool,
    pub models: Vec<Model>,
}

/// The providers that have a model ready, by name.
pub async fn list(api: &SystemApi) -> Vec<Provider> {
    let packages = match api.packages(LABEL, VERSION).await {
        Ok(packages) => packages,
        Err(err) => {
            tracing::warn!(%err, "couldn't list the speech-to-text providers");
            return Vec::new();
        }
    };
    let answers = join_all(packages.into_iter().map(|package| async move {
        match models(api, &package.name).await {
            Ok(list) => Some(Provider {
                id: package.name,
                name: list.name,
                dev: package.kind == "tunnel",
                models: list.models,
            }),
            Err(err) => {
                tracing::warn!(provider = package.name, %err, "a speech-to-text provider didn't answer");
                None
            }
        }
    }))
    .await;
    let mut providers: Vec<_> = answers
        .into_iter()
        .flatten()
        .filter(|provider| !provider.models.is_empty())
        .collect();
    providers.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
    providers
}

/// What a provider says its models are.
async fn models(api: &SystemApi, provider: &str) -> Result<ModelList, String> {
    let (url, token) = api.system()?;
    api.http
        .get(format!("{url}/pkg/{provider}{MODELS_PATH}"))
        .timeout(LIST_TIMEOUT)
        .bearer_auth(token)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|err| err.to_string())?
        .json()
        .await
        .map_err(|err| err.to_string())
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/voice/recognizers", get(recognizers))
        .route("/voice/recognizer", get(recognizer))
        .route("/voice/listen", get(listen))
}

/// The models to choose from in the settings.
async fn recognizers(_user: User, State(state): State<AppState>) -> Json<Vec<Provider>> {
    Json(list(state.providers.system_api()).await)
}

/// The chosen model, as its provider says it is now.
#[derive(Serialize)]
struct Chosen {
    #[serde(flatten)]
    choice: Recognizer,
    /// Its name, languages and so on; null when it can't listen now.
    ready: Option<Model>,
    /// Why it can't, for people.
    problem: Option<String>,
}

/// What listens to the voice panel: null for the browser.
async fn recognizer(
    _user: User,
    State(state): State<AppState>,
) -> Result<Json<Option<Chosen>>, ApiError> {
    let Some(choice) = settings::load(&state.db).await?.speech_to_text else {
        return Ok(Json(None));
    };
    let found = match models(state.providers.system_api(), &choice.provider).await {
        Ok(list) => list
            .models
            .into_iter()
            .find(|model| model.id == choice.model)
            .ok_or_else(|| {
                format!("{} doesn't have the speech model {} now.", list.name, choice.model)
            }),
        Err(err) => {
            tracing::warn!(provider = choice.provider, %err, "the speech-to-text provider didn't answer");
            Err(unreachable(&choice.provider))
        }
    };
    let (ready, problem) = match found {
        Ok(model) => (Some(model), None),
        Err(problem) => (None, Some(problem)),
    };
    Ok(Json(Some(Chosen { choice, ready, problem })))
}

fn unreachable(provider: &str) -> String {
    format!("The speech-to-text provider {provider} isn't there, or doesn't answer.")
}

#[derive(Deserialize)]
struct Whom {
    /// Not only the user, though they recorded their voice.
    #[serde(default)]
    everyone: bool,
}

/// Whom to listen to alone, with which of their recordings they had when it began.
struct Speaker {
    user: User,
    voice: Option<own_voice::Version>,
}

/// Listens with the chosen model: the provider API's own connection, but that the model a page
/// names doesn't count, and that the user's voice is added.
async fn listen(
    user: User,
    State(state): State<AppState>,
    Query(Whom { everyone }): Query<Whom>,
    upgrade: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    let chosen = settings::load(&state.db).await?.speech_to_text;
    let speaker = match everyone {
        true => None,
        false => Some(Speaker { user, voice: own_voice::version(&state.db, user).await? }),
    };
    let api = state.providers.system_api().clone();
    Ok(upgrade
        .max_message_size(MAX_READ_BYTES)
        .max_frame_size(MAX_READ_BYTES)
        .on_upgrade(|mut page| async move {
            // A page can't read why a connection was refused, so it's told on it.
            if let Err(error) = pass_on(&api, &state.db, chosen, speaker, &mut page).await {
                close(page, error).await;
            }
        }))
}

/// Why it's over, to tell the page, as an error of the provider API; `None` when everything was said
/// already.
type End = Option<Value>;

fn error(code: ErrorCode, message: impl Into<String>) -> End {
    Some(json!(Event::Error { code, message: message.into() }))
}

/// Not one of the API's: the user recorded their voice anew or deleted it, and the page just starts to
/// listen again, with what there is now.
fn voice_changed() -> End {
    let message = "Your recorded voice was changed. Start listening again.";
    Some(json!({ "type": "error", "code": "voice_changed", "message": message }))
}

fn unreadable() -> End {
    error(ErrorCode::BadRequest, "a message couldn't be read, or was too large")
}

fn too_large() -> End {
    error(
        ErrorCode::BadRequest,
        format!("a message may have at most {MAX_AUDIO_BYTES} bytes"),
    )
}

/// Comes back once the settings choose something else than this. The setting says where the audio
/// goes, so it holds for who's listened to already, too.
async fn is_changed(db: &SqlitePool, chosen: &Recognizer) {
    let mut checks = tokio::time::interval(CHECK_CHOICE);
    loop {
        checks.tick().await;
        match settings::load(db).await {
            Ok(settings) if settings.speech_to_text.as_ref() != Some(chosen) => return,
            Ok(_) => {}
            Err(_) => tracing::warn!("couldn't check whether the speech-to-text setting changed"),
        }
    }
}

/// Comes back once the user has another recording of their voice than when it began, or none any more:
/// what the provider has of it is gone with the connection.
async fn is_recorded(db: &SqlitePool, speaker: &Option<Speaker>) {
    let Some(Speaker { user, voice }) = speaker else {
        return std::future::pending().await;
    };
    let mut checks = tokio::time::interval(CHECK_CHOICE);
    loop {
        checks.tick().await;
        match own_voice::version(db, *user).await {
            Ok(now) if now != *voice => return,
            Ok(_) => {}
            Err(_) => tracing::warn!("couldn't check whether the recorded voice changed"),
        }
    }
}

/// The user's voice for the start, when there's a recording and the model can listen to one voice.
async fn voice_for(
    api: &SystemApi,
    db: &SqlitePool,
    chosen: &Recognizer,
    speaker: &Option<Speaker>,
) -> Result<Option<String>, End> {
    let Some(Speaker { user, voice: Some(_) }) = speaker else {
        return Ok(None);
    };
    let list = models(api, &chosen.provider).await.map_err(|err| {
        tracing::warn!(provider = chosen.provider, %err, "the speech-to-text provider didn't answer");
        error(ErrorCode::Failed, unreachable(&chosen.provider))
    })?;
    if !list.models.iter().any(|model| model.id == chosen.model && model.one_voice) {
        return Ok(None);
    }
    let voice = own_voice::load(db, *user).await.map_err(|_| {
        error(ErrorCode::Failed, "The recording of your voice couldn't be read.")
    })?;
    Ok(voice.map(|voice| BASE64_STANDARD.encode(voice)))
}

/// Connects the page with the provider, until one of them ends it, or the settings choose another.
/// `Ok` when the page did.
async fn pass_on(
    api: &SystemApi,
    db: &SqlitePool,
    chosen: Option<Recognizer>,
    speaker: Option<Speaker>,
    page: &mut WebSocket,
) -> Result<(), End> {
    let Some(chosen) = chosen else {
        return Err(error(
            ErrorCode::NotReady,
            "The settings leave speech recognition to the browser now.",
        ));
    };
    let Recognizer { provider: name, model } = chosen.clone();
    let first = match timeout(Duration::from_secs(SILENT_SECONDS), page.recv()).await {
        Ok(Some(Ok(Message::Text(text)))) if text.len() > MAX_AUDIO_BYTES => {
            return Err(too_large());
        }
        Ok(Some(Ok(Message::Text(text)))) => serde_json::from_str(&text).ok(),
        Ok(Some(Ok(_))) | Err(_) => None,
        Ok(Some(Err(_))) => return Err(unreadable()),
        Ok(None) => return Ok(()),
    };
    let Some(Request::Start { language, .. }) = first else {
        return Err(error(ErrorCode::BadRequest, "the first message must be a start"));
    };
    let voice = voice_for(api, db, &chosen, &speaker).await?;
    let mut provider = connect(api, &name).await.map_err(|err| {
        tracing::warn!(provider = name, %err, "couldn't connect to the speech-to-text provider");
        error(ErrorCode::Failed, unreachable(&name))
    })?;
    let lost = || {
        error(
            ErrorCode::Failed,
            format!("The connection to the speech-to-text provider {name} was lost."),
        )
    };
    let one_voice = voice.is_some();
    let start = serde_json::to_string(&Request::Start { model, language, voice })
        .expect("requests are JSON");
    provider
        .send(tungstenite::Message::text(start))
        .await
        .map_err(|_| lost())?;

    let (mut to_provider, mut from_provider) = provider.split();
    let (mut to_page, mut from_page) = page.split();
    let stopped = AtomicBool::new(false);
    let up = async {
        while let Some(message) = from_page.next().await {
            // It's told in case it's still there, and sent what can't be read.
            let Ok(message) = message else {
                return Err(unreadable());
            };
            let message = match message {
                Message::Binary(audio) if audio.len() > MAX_AUDIO_BYTES => return Err(too_large()),
                Message::Text(text) if text.len() > MAX_AUDIO_BYTES => return Err(too_large()),
                Message::Binary(audio) => tungstenite::Message::Binary(audio),
                Message::Text(text) => {
                    match serde_json::from_str(&text) {
                        Ok(Request::Stop) => stopped.store(true, Ordering::Relaxed),
                        // One without a voice may not know it.
                        Ok(Request::Expect { .. }) if one_voice => {}
                        // Nothing else comes after the start: the page doesn't choose the model.
                        _ => continue,
                    }
                    tungstenite::Message::text(text.as_str())
                }
                Message::Close(_) => break,
                Message::Ping(_) | Message::Pong(_) => continue,
            };
            // Once the provider is gone, the other direction says so.
            let _ = to_provider.send(message).await;
        }
        Ok(())
    };
    let down = async {
        let mut told = false;
        while let Some(Ok(message)) = from_provider.next().await {
            let tungstenite::Message::Text(text) = message else {
                continue;
            };
            told |= matches!(serde_json::from_str(&text), Ok(Event::Error { .. }));
            if to_page.send(Message::text(text.as_str())).await.is_err() {
                break;
            }
        }
        if told || stopped.load(Ordering::Relaxed) { None } else { lost() }
    };
    tokio::select! {
        ended = up => ended,
        end = down => Err(end),
        () = is_changed(db, &chosen) => Err(error(
            ErrorCode::NotReady,
            "The settings choose something else for speech to text now. Start listening again to use it.",
        )),
        () = is_recorded(db, &speaker) => Err(voice_changed()),
    }
}

async fn connect(
    api: &SystemApi,
    provider: &str,
) -> Result<WebSocketStream<MaybeTlsStream<TcpStream>>, String> {
    let (url, token) = api.system()?;
    // `http` becomes `ws`, and `https` `wss`.
    let url = format!("{url}/pkg/{provider}{LISTEN_PATH}").replacen("http", "ws", 1);
    let mut request = url.into_client_request().map_err(|err| err.to_string())?;
    let bearer = format!("Bearer {token}").parse().map_err(|_| "the token is no header value")?;
    request.headers_mut().insert(AUTHORIZATION, bearer);
    match timeout(CONNECT_TIMEOUT, connect_async(request)).await {
        Ok(Ok((socket, _))) => Ok(socket),
        Ok(Err(err)) => Err(err.to_string()),
        Err(_) => Err("it took too long".into()),
    }
}

/// Closes the page's connection, after the error if there is one.
async fn close(mut page: WebSocket, end: End) {
    if let Some(error) = end
        && page.send(Message::text(error.to_string())).await.is_err()
    {
        return;
    }
    if page.send(Message::Close(None)).await.is_err() {
        return;
    }
    // The audio that's still on its way is read to its end: left unread, it would reset the
    // connection, and the page might not get to see the error.
    let _ = timeout(CLOSING, async {
        loop {
            match page.recv().await {
                Some(Ok(Message::Close(_))) => break,
                Some(Ok(_)) => {}
                // Nothing can be read after a message that was too large, so the page gets the time instead.
                Some(Err(_)) | None => std::future::pending().await,
            }
        }
    })
    .await;
}

#[cfg(test)]
mod tests;
