//! The brxsys text-to-speech provider API: how packages turn texts into speech. Callers and
//! providers both depend on this crate. A provider is a package (or a dev tunnel) with the label
//! [`LABEL`] set to the API version it speaks, [`VERSION`]. It's called through the system's proxy,
//! at `/pkg/<provider>/` followed by the paths below.
//!
//! Version 1:
//! - `GET` [`VOICES_PATH`] returns a [`VoiceList`]: the provider's name and the voices that are
//!   ready. An empty list means it can't speak yet (e.g. no voice was downloaded).
//! - `POST` [`SPEAK_PATH`] takes a [`SpeakRequest`] and answers with the speech as a WAV file
//!   ([`AUDIO_TYPE`]): 16-bit samples, one channel, at the voice's own sample rate, which is in the
//!   file's header.
//!
//! A request that can't be answered gets an HTTP error and an [`ErrorBody`],
//! `{ "error": "..." }`, with a message for people:
//! - `400`: a bad request, e.g. no text, or a longer one or another speed than the limits below
//!   (`413` when the whole body is too big).
//! - `404`: the provider has no such voice.
//! - `409`: the voice isn't ready, or was removed while the request waited or was spoken.
//! - `503`: too many requests are waiting. Try again later.
//! - `500`: the voice couldn't be loaded or run.
//!
//! The answer comes when all of the text is spoken, so callers send a sentence at a time: the first
//! can be played while the next is made. A caller that disconnects cancels its request.
//!
//! Texts are plain: markup is read out or skipped, never followed. One with nothing to say in it may
//! give a WAV without samples. Providers keep neither the texts nor the speech, and log neither.

use serde::{Deserialize, Serialize};

pub const LABEL: &str = "brxsys.tts-provider";
pub const VERSION: &str = "1";
pub const VOICES_PATH: &str = "/tts/v1/voices";
pub const SPEAK_PATH: &str = "/tts/v1/speak";

/// The `Content-Type` of the speech.
pub const AUDIO_TYPE: &str = "audio/wav";

/// The longest text of a [`SpeakRequest`], in characters (Unicode code points): a long sentence, or
/// a few short ones.
pub const MAX_TEXT_CHARS: usize = 1000;
/// The slowest [`SpeakRequest::speed`].
pub const MIN_SPEED: f32 = 0.5;
/// The fastest [`SpeakRequest::speed`].
pub const MAX_SPEED: f32 = 2.0;

/// `GET /tts/v1/voices`: what a provider can speak with now.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct VoiceList {
    /// The provider's name for people.
    pub name: String,
    pub voices: Vec<Voice>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Voice {
    /// What the provider is asked for.
    pub id: String,
    /// For people, e.g. "Anna".
    pub name: String,
    /// The languages it speaks, as ISO 639-1 codes, e.g. `hu`. It reads every text as if it were in
    /// one of them.
    pub languages: Vec<String>,
}

/// `POST /tts/v1/speak`
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SpeakRequest {
    /// The id of one of the provider's voices.
    pub voice: String,
    /// At most [`MAX_TEXT_CHARS`] characters, and not only spaces.
    pub text: String,
    /// How fast it speaks, from [`MIN_SPEED`] to [`MAX_SPEED`]: 2 is twice as fast as the voice
    /// speaks by itself, which is 1 and the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<f32>,
}

/// The body of every HTTP error.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ErrorBody {
    pub error: String,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reads_and_writes_requests() {
        let body = json!({"voice": "v", "text": "Szia!"});
        let request: SpeakRequest = serde_json::from_value(body.clone()).unwrap();
        assert_eq!(request.speed, None);
        assert_eq!(serde_json::to_value(&request).unwrap(), body);
        let body = json!({"voice": "v", "text": "Szia!", "speed": 1.5});
        let request: SpeakRequest = serde_json::from_value(body.clone()).unwrap();
        assert_eq!(request.speed, Some(1.5));
        assert_eq!(serde_json::to_value(&request).unwrap(), body);
    }

    #[test]
    fn reads_lists_with_unknown_fields() {
        let list: VoiceList = serde_json::from_value(json!({"name": "P", "voices": [
            {"id": "a", "name": "A", "languages": ["hu"], "later": true}
        ]}))
        .unwrap();
        assert_eq!(list.voices[0].languages, ["hu"]);
    }
}
