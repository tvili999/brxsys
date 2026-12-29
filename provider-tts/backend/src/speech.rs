//! The text-to-speech provider API (see `brxsys-tts-provider-api`), for other packages. The settings
//! page plays its samples with it too.

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State, rejection::JsonRejection},
    http::{StatusCode, header::CONTENT_TYPE},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use brxsys_tts_provider_api::{
    AUDIO_TYPE, MAX_SPEED, MAX_TEXT_CHARS, MIN_SPEED, SPEAK_PATH, SpeakRequest, VOICES_PATH, Voice,
    VoiceList,
};

use crate::{AppState, engine::Speech, error::Refused, worker::Failure};

/// Room for the longest text, also when JSON escapes all of it (12 bytes for an emoji).
const MAX_BODY_BYTES: usize = 12 * MAX_TEXT_CHARS + 1024;

pub fn router() -> Router<AppState> {
    Router::new().route(VOICES_PATH, get(voices)).route(
        SPEAK_PATH,
        post(speak).layer(DefaultBodyLimit::max(MAX_BODY_BYTES)),
    )
}

async fn voices(State(state): State<AppState>) -> Json<VoiceList> {
    let store = &state.store;
    Json(VoiceList {
        name: "Piper voices".into(),
        voices: store
            .specs()
            .iter()
            .filter(|spec| store.is_ready(spec))
            .map(|spec| Voice {
                id: spec.id.into(),
                name: spec.name.into(),
                languages: vec![spec.language.into()],
            })
            .collect(),
    })
}

async fn speak(
    State(state): State<AppState>,
    request: Result<Json<SpeakRequest>, JsonRejection>,
) -> Result<Response, Refused> {
    let Json(request) = request.map_err(|err| {
        let status = match err.status() {
            StatusCode::PAYLOAD_TOO_LARGE => StatusCode::PAYLOAD_TOO_LARGE,
            _ => StatusCode::BAD_REQUEST,
        };
        Refused(status, err.body_text())
    })?;
    let speed = request.speed.unwrap_or(1.0);
    check(&request.text, speed).map_err(|message| Refused(StatusCode::BAD_REQUEST, message))?;
    let spec = state.store.find(&request.voice).ok_or_else(|| {
        Refused(
            StatusCode::NOT_FOUND,
            format!("unknown voice {:?}", request.voice),
        )
    })?;
    if !state.store.is_ready(spec) {
        return Err(refuse(spec.name, Failure::NotReady));
    }
    let speech = state
        .worker
        .speak(spec, request.text, speed)
        .await
        .map_err(|failure| refuse(spec.name, failure))?;
    Ok(([(CONTENT_TYPE, AUDIO_TYPE)], wav(&speech)).into_response())
}

fn check(text: &str, speed: f32) -> Result<(), String> {
    if text.trim().is_empty() {
        return Err("no text to speak".into());
    }
    let length = text.chars().count();
    if length > MAX_TEXT_CHARS {
        return Err(format!(
            "the text is too long: {length} characters, of at most {MAX_TEXT_CHARS}"
        ));
    }
    if !(MIN_SPEED..=MAX_SPEED).contains(&speed) {
        return Err(format!(
            "the speed must be from {MIN_SPEED} to {MAX_SPEED}, not {speed}"
        ));
    }
    Ok(())
}

fn refuse(voice: &str, failure: Failure) -> Refused {
    match failure {
        Failure::Busy => Refused(
            StatusCode::SERVICE_UNAVAILABLE,
            "too many requests are waiting, try again later".into(),
        ),
        Failure::NotReady => Refused(
            StatusCode::CONFLICT,
            format!(
                "{voice} isn't downloaded: get it in the settings of the text-to-speech provider"
            ),
        ),
        Failure::Broken(error) => Refused(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("{voice} couldn't speak: {error}"),
        ),
    }
}

/// A WAV file of it.
pub fn wav(speech: &Speech) -> Vec<u8> {
    const SAMPLE_BYTES: u16 = 2;
    // The longest text is some minutes of speech, which is far from filling a u32.
    let size = speech.samples.len() as u32 * u32::from(SAMPLE_BYTES);
    let mut file = Vec::with_capacity(44 + size as usize);
    file.extend(b"RIFF");
    file.extend((36 + size).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16u32.to_le_bytes());
    file.extend(1u16.to_le_bytes()); // PCM
    file.extend(1u16.to_le_bytes()); // channels
    file.extend(speech.sample_rate.to_le_bytes());
    file.extend((speech.sample_rate * u32::from(SAMPLE_BYTES)).to_le_bytes());
    file.extend(SAMPLE_BYTES.to_le_bytes());
    file.extend((8 * SAMPLE_BYTES).to_le_bytes());
    file.extend(b"data");
    file.extend(size.to_le_bytes());
    file.extend(
        speech
            .samples
            .iter()
            .flat_map(|sample| sample.to_le_bytes()),
    );
    file
}
