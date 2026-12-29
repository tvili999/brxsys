//! The brxsys speech-to-text provider API: how packages turn speech into text while it's spoken.
//! Callers and providers both depend on this crate. A provider is a package (or a dev tunnel) with
//! the label [`LABEL`] set to the API version it speaks, [`VERSION`]. It's called through the
//! system's proxy, at `/pkg/<provider>/` followed by the paths below.
//!
//! Version 1:
//! - `GET` [`MODELS_PATH`] returns a [`ModelList`]: the provider's name and the models that are
//!   ready. An empty list means it can't listen yet (e.g. no model was downloaded).
//! - `GET` [`LISTEN_PATH`] is a WebSocket on which one speaker is listened to.
//!
//! # Listening
//!
//! The caller's first message is a [`Request::Start`], as text. After it come binary messages with
//! the audio as it's spoken: 16-bit little-endian samples, one channel, [`SAMPLE_RATE`] a second, at
//! most [`MAX_AUDIO_BYTES`] in a message (some 20 to 100 ms suit best). Audio goes on through the
//! silences too: a provider may give up when none comes for [`SILENT_SECONDS`], also when the caller
//! still sends pings. It needn't wait for [`Event::Ready`]: what's said before is recognized once the
//! model is loaded.
//!
//! [`Request::Stop`] ends it: the provider recognizes what it still has, sends the events of that,
//! and closes the connection. A caller that closes it instead gets nothing more.
//!
//! The provider answers with [`Event`]s, as text. All their times are in ms of the audio, from its
//! first sample on. Speech comes in stretches, with silence between them:
//! - [`Event::SpeechStarted`] and [`Event::SpeechEnded`] are around each. They come as soon as
//!   they're noticed, which is a little after their time.
//! - Its text comes in one or more [`Event::Phrase`]s, in order. The stretch's last one has `last`
//!   set, and is always sent, also when nothing was understood: its text is empty then. Recognizing
//!   takes time, so phrases also come after the stretch's end, or after the next one's start.
//! - [`Event::Interim`], from models that have it ([`Model::interim`]), is what was understood so
//!   far of the phrase that comes next. It may still change.
//!
//! When a user's turn is over is up to the caller: a stretch ends at each short pause.
//!
//! What goes wrong is an [`Event::Error`], with a message for people, after which the provider
//! closes the connection. One that closes without it, and without having been told to stop, was
//! lost.
//!
//! Other HTTP errors have an [`ErrorBody`], `{ "error": "..." }`.
//!
//! Providers keep neither the audio nor the text, and log neither.

use serde::{Deserialize, Serialize};

pub const LABEL: &str = "brxsys.stt-provider";
pub const VERSION: &str = "1";
pub const MODELS_PATH: &str = "/stt/v1/models";
pub const LISTEN_PATH: &str = "/stt/v1/listen";

/// How many samples the audio has in a second.
pub const SAMPLE_RATE: u32 = 16_000;
/// The most audio in one message, in bytes: two seconds. A larger message is a
/// [`ErrorCode::BadRequest`].
pub const MAX_AUDIO_BYTES: usize = 64_000;
/// How long a provider waits for a message at least before it gives up on the caller.
pub const SILENT_SECONDS: u64 = 30;

/// `GET /stt/v1/models`: what a provider can listen with now.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ModelList {
    /// The provider's name for people.
    pub name: String,
    pub models: Vec<Model>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Model {
    /// What the provider is asked for.
    pub id: String,
    /// For people, e.g. "Parakeet TDT 0.6B v3".
    pub name: String,
    /// The languages it recognizes, as ISO 639-1 codes, e.g. `en`. It follows a change between them
    /// by itself.
    pub languages: Vec<String>,
    /// Whether it sends [`Event::Interim`].
    pub interim: bool,
}

/// What the caller says, as a text message.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    /// The first message.
    Start {
        /// The id of one of the provider's models.
        model: String,
        /// The language that's spoken, if it's known, as an ISO 639-1 code. A hint: a model may
        /// recognize the others too, or not use it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        language: Option<String>,
    },
    /// No more audio comes: finish, then close.
    Stop,
}

/// What the provider says, as a text message. Times are in ms from the first sample.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// The model is loaded.
    Ready,
    SpeechStarted {
        at: u64,
    },
    /// The phrase that's being said, as understood so far.
    Interim {
        text: String,
    },
    /// Text that won't change any more.
    Phrase {
        /// Empty when nothing was understood.
        text: String,
        /// The language it was understood in, if the model tells.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        language: Option<String>,
        /// When it was said.
        start: u64,
        end: u64,
        /// How long recognizing it took, in ms, without the time it waited for its turn.
        took: u64,
        /// Whether it's the last one of its stretch of speech.
        last: bool,
    },
    SpeechEnded {
        at: u64,
    },
    /// It doesn't listen any more.
    Error {
        code: ErrorCode,
        /// For people.
        message: String,
    },
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// The caller sent something that isn't in this API, or no audio for too long.
    BadRequest,
    /// The provider has no such model.
    UnknownModel,
    /// The model isn't ready, or was removed while it listened.
    NotReady,
    /// Too many are listened to already. Try again later.
    Busy,
    /// The model couldn't be loaded or run.
    Failed,
    /// Any other, also ones that are only added later.
    #[serde(other)]
    Other,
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
        let start: Request = serde_json::from_value(json!({"type": "start", "model": "m"})).unwrap();
        assert_eq!(start, Request::Start { model: "m".into(), language: None });
        assert_eq!(serde_json::to_value(&start).unwrap(), json!({"type": "start", "model": "m"}));
        assert_eq!(serde_json::to_value(Request::Stop).unwrap(), json!({"type": "stop"}));
        assert!(serde_json::from_value::<Request>(json!({"type": "start"})).is_err());
    }

    #[test]
    fn reads_and_writes_events() {
        let json = json!({
            "type": "phrase", "text": "Hi", "start": 20, "end": 900, "took": 100, "last": true,
        });
        let phrase: Event = serde_json::from_value(json.clone()).unwrap();
        assert!(matches!(&phrase, Event::Phrase { language: None, end: 900, .. }));
        assert_eq!(serde_json::to_value(&phrase).unwrap(), json);
        assert_eq!(serde_json::to_value(Event::Ready).unwrap(), json!({"type": "ready"}));
    }

    #[test]
    fn reads_what_later_providers_add() {
        let list: ModelList = serde_json::from_value(json!({"name": "P", "models": [
            {"id": "a", "name": "A", "languages": ["en"], "interim": false, "later": true}
        ]}))
        .unwrap();
        assert_eq!(list.models[0].languages, ["en"]);
        let error = json!({"type": "error", "code": "later", "message": "No"});
        let error: Event = serde_json::from_value(error).unwrap();
        assert_eq!(error, Event::Error { code: ErrorCode::Other, message: "No".into() });
    }
}
