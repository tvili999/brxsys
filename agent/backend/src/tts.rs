//! Text-to-speech providers: packages (or dev tunnels) with the `brxsys.tts-provider` label, called
//! through the system's proxy (see `brxsys-tts-provider-api`). Each user chooses, for each language
//! of the voice panel, one of their voices or the browser's own.
//!
//! The page asks here for a sentence at a time, and it's passed on to the chosen voice: only packages
//! may call each other. Neither the texts nor the speech are kept or logged. The chosen voice is never
//! replaced by another: the page says that it's missing, and stays silent.

use std::{collections::HashMap, time::Duration};

use axum::{
    Json, Router,
    extract::State,
    http::header::CONTENT_TYPE,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use brxsys_tts_provider_api::{
    AUDIO_TYPE, ErrorBody, LABEL, MAX_TEXT_CHARS, SPEAK_PATH, SpeakRequest, VERSION, VOICES_PATH,
    Voice, VoiceList,
};
use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::{AppState, error::ApiError, system_api::SystemApi, user::User, voice::check_language};

/// How long a provider gets to list its voices.
const LIST_TIMEOUT: Duration = Duration::from_secs(5);
/// How long it gets to speak a sentence, also when it has to load the voice first.
const SPEAK_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Serialize)]
pub struct Provider {
    /// The package's name.
    pub id: String,
    pub name: String,
    /// A dev tunnel rather than an installed package.
    pub dev: bool,
    pub voices: Vec<Voice>,
}

/// A voice of a text-to-speech provider.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct VoiceChoice {
    /// The package's name.
    pub provider: String,
    pub voice: String,
}

/// What a user chose, by language; `None` is the browser's voice.
pub type Choices = HashMap<String, Option<VoiceChoice>>;

/// The providers that have a voice ready, by name.
async fn list(api: &SystemApi) -> Vec<Provider> {
    let packages = match api.packages(LABEL, VERSION).await {
        Ok(packages) => packages,
        Err(err) => {
            tracing::warn!(%err, "couldn't list the text-to-speech providers");
            return Vec::new();
        }
    };
    let answers = join_all(packages.into_iter().map(|package| async move {
        match voices(api, &package.name).await {
            Ok(list) => Some(Provider {
                id: package.name,
                name: list.name,
                dev: package.kind == "tunnel",
                voices: list.voices,
            }),
            Err(err) => {
                tracing::warn!(provider = package.name, %err, "a text-to-speech provider didn't answer");
                None
            }
        }
    }))
    .await;
    let mut providers: Vec<_> = answers
        .into_iter()
        .flatten()
        .filter(|provider| !provider.voices.is_empty())
        .collect();
    providers.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
    providers
}

/// What a provider says its voices are.
async fn voices(api: &SystemApi, provider: &str) -> Result<VoiceList, String> {
    let (url, token) = api.system()?;
    api.http
        .get(format!("{url}/pkg/{provider}{VOICES_PATH}"))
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

/// The voices the user chose; the languages left out have the browser's.
pub async fn choices(db: &SqlitePool, user: User) -> Result<Choices, ApiError> {
    let rows: Vec<(String, String, String)> =
        sqlx::query_as("SELECT language, provider, voice FROM voice_choices WHERE user_id = ?")
            .bind(user.0)
            .fetch_all(db)
            .await?;
    Ok(rows
        .into_iter()
        .map(|(language, provider, voice)| (language, Some(VoiceChoice { provider, voice })))
        .collect())
}

/// Checks that the voices are there now and speak the languages they're chosen for.
pub async fn check(api: &SystemApi, choices: &Choices) -> Result<(), ApiError> {
    for language in choices.keys() {
        check_language(language)?;
    }
    if choices.values().all(Option::is_none) {
        return Ok(());
    }
    let providers = list(api).await;
    for (language, choice) in choices {
        let Some(VoiceChoice { provider, voice }) = choice else {
            continue;
        };
        let found = providers
            .iter()
            .filter(|found| found.id == *provider)
            .flat_map(|found| &found.voices)
            .find(|found| found.id == *voice);
        let problem = match found {
            None => format!("there's no voice {voice} of a provider {provider} now"),
            Some(found) if !found.languages.contains(language) => {
                format!("{} doesn't speak {language}", found.name)
            }
            Some(_) => continue,
        };
        return Err(ApiError::BadRequest(problem));
    }
    Ok(())
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/voice/voices", get(offered))
        .route("/voice/speak", post(speak))
}

/// The voices to choose from in the settings.
async fn offered(_user: User, State(state): State<AppState>) -> Json<Vec<Provider>> {
    Json(list(state.providers.system_api()).await)
}

#[derive(Deserialize)]
struct Speak {
    language: String,
    text: String,
}

/// Speaks a text with the voice the user chose for its language, as a WAV file. A page that goes
/// away cancels it. When that voice can't, it's a 409 with why, for the user.
async fn speak(
    user: User,
    State(state): State<AppState>,
    Json(Speak { language, text }): Json<Speak>,
) -> Result<Response, ApiError> {
    check_language(&language)?;
    if !text.contains(char::is_alphanumeric) || text.chars().count() > MAX_TEXT_CHARS {
        return Err(ApiError::BadRequest(format!(
            "a text to speak must be 1-{MAX_TEXT_CHARS} characters, with a letter or a number"
        )));
    }
    let Some(choice) = choices(&state.db, user).await?.remove(&language).flatten() else {
        return Err(ApiError::Conflict(
            "The settings leave this language to the browser's voice now.".into(),
        ));
    };
    let speech = ask(state.providers.system_api(), &choice, text).await;
    let speech = speech.map_err(ApiError::Conflict)?;
    Ok(([(CONTENT_TYPE, AUDIO_TYPE)], speech).into_response())
}

/// The speech, or why there's none, for people.
async fn ask(
    api: &SystemApi,
    VoiceChoice { provider, voice }: &VoiceChoice,
    text: String,
) -> Result<Vec<u8>, String> {
    let unreachable = |err: String| {
        tracing::warn!(provider, %err, "the text-to-speech provider didn't answer");
        format!("The text-to-speech provider {provider} isn't there, or doesn't answer.")
    };
    let (url, token) = api.system()?;
    let response = api
        .http
        .post(format!("{url}/pkg/{provider}{SPEAK_PATH}"))
        .timeout(SPEAK_TIMEOUT)
        .bearer_auth(token)
        .json(&SpeakRequest { voice: voice.clone(), text, speed: None })
        .send()
        .await
        .map_err(|err| unreachable(err.to_string()))?;
    let status = response.status();
    if !status.is_success() {
        return Err(match response.json::<ErrorBody>().await {
            Ok(ErrorBody { error }) => {
                format!("The voice {voice} of {provider} can't speak now: {error}")
            }
            Err(_) => unreachable(status.to_string()),
        });
    }
    let speech = response.bytes().await.map_err(|err| unreachable(err.to_string()))?;
    Ok(speech.into())
}

#[cfg(test)]
mod tests;
