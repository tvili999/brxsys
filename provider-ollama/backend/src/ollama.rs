//! Ollama's own API (`/api/...`): the calls the provider makes, and what their failures mean to
//! the agent. The native API rather than the OpenAI-compatible one, as only it takes a context
//! length and says what a model can do.

use std::{collections::HashMap, sync::Arc, time::Duration};

use axum::http::StatusCode;
use brxsys_provider_api::Event;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the server may send nothing: it's silent while it loads a model and reads the prompt,
/// which takes many minutes for a big one without a GPU.
const READ_TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// How much of an error body that isn't Ollama's JSON is kept, e.g. a proxy's HTML page.
const MAX_ERROR_TEXT: usize = 500;

pub struct Api {
    http: reqwest::Client,
}

/// A model on the server (`GET /api/tags`).
#[derive(Deserialize, Clone, Debug, Default)]
pub struct Tag {
    pub name: String,
    #[serde(default)]
    pub details: ModelDetails,
    /// Empty from older servers.
    #[serde(default)]
    pub capabilities: Vec<String>,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct ModelDetails {
    pub parameter_size: String,
    pub quantization_level: String,
    /// The most the model was made for.
    pub context_length: u64,
}

/// What a model is (`POST /api/show`). Older servers leave out much of it.
#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Show {
    pub capabilities: Vec<String>,
    pub details: ModelDetails,
    pub model_info: HashMap<String, Value>,
    /// The Modelfile's parameters, one `name value` a line.
    pub parameters: String,
    pub thinking: Option<Thinking>,
    /// The context length the server gives the model, when it's set rather than automatic.
    pub serving_context_length: u64,
    /// Set for a cloud model, which the server passes on.
    pub remote_host: String,
}

/// The `think` values a model takes: booleans and level names.
#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Thinking {
    pub values: Vec<Value>,
    pub default: Value,
}

/// A loaded model (`GET /api/ps`).
#[derive(Deserialize, Clone, Debug)]
pub struct Running {
    pub name: String,
    #[serde(default)]
    pub context_length: u64,
}

#[derive(Deserialize)]
struct Models<T> {
    models: Vec<T>,
}

/// A call that failed.
#[derive(Debug)]
pub struct Failure {
    /// The response's, when there was one.
    pub status: Option<StatusCode>,
    /// For people.
    pub message: String,
}

impl Api {
    pub fn new() -> Arc<Self> {
        // reqwest's TLS needs a crypto provider (see main.rs); tests build one without main.
        let _ = rustls::crypto::ring::default_provider().install_default();
        let http = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(READ_TIMEOUT)
            .build()
            .expect("the HTTP client builds");
        Arc::new(Self { http })
    }

    /// The models on the server at `address`.
    pub async fn tags(&self, address: &str, timeout: Duration) -> Result<Vec<Tag>, Failure> {
        let request = self.http.get(format!("{address}/api/tags"));
        let models: Models<Tag> = read(request.timeout(timeout)).await?;
        Ok(models.models)
    }

    /// The models loaded now.
    pub async fn running(&self, address: &str, timeout: Duration) -> Result<Vec<Running>, Failure> {
        let request = self.http.get(format!("{address}/api/ps"));
        let models: Models<Running> = read(request.timeout(timeout)).await?;
        Ok(models.models)
    }

    pub async fn show(
        &self,
        address: &str,
        model: &str,
        timeout: Duration,
    ) -> Result<Show, Failure> {
        let request = self.http.post(format!("{address}/api/show"));
        read(request.json(&json!({ "model": model })).timeout(timeout)).await
    }

    /// Sends a chat request. Ok is the response, its lines still to come.
    pub async fn chat(&self, address: &str, body: &Value) -> Result<reqwest::Response, Failure> {
        send(self.http.post(format!("{address}/api/chat")).json(body)).await
    }
}

async fn send(request: reqwest::RequestBuilder) -> Result<reqwest::Response, Failure> {
    let response = request.send().await.map_err(|err| Failure {
        status: None,
        message: format!("couldn't reach the Ollama server: {}", reason(&err)),
    })?;
    if response.status().is_success() {
        return Ok(response);
    }
    let status = response.status();
    let body = response.bytes().await.unwrap_or_default();
    let text = match serde_json::from_slice::<Value>(&body) {
        Ok(body) if body["error"].is_string() => body["error"].as_str().unwrap().to_owned(),
        _ => String::from_utf8_lossy(&body).into_owned(),
    };
    let text = match text.trim() {
        "" => "no details",
        text => &text[..text.floor_char_boundary(MAX_ERROR_TEXT)],
    };
    Err(Failure {
        status: Some(status),
        message: format!("the Ollama server answered {status}: {text}"),
    })
}

async fn read<T: DeserializeOwned>(request: reqwest::RequestBuilder) -> Result<T, Failure> {
    let response = send(request).await?;
    response.json().await.map_err(|err| Failure {
        status: None,
        message: if err.is_timeout() {
            "the Ollama server didn't answer in time".into()
        } else {
            "what's at this address doesn't answer like an Ollama server".into()
        },
    })
}

/// Why a call didn't get through, in short: reqwest's own message says only that it didn't.
pub fn reason(err: &reqwest::Error) -> String {
    if err.is_timeout() {
        return "it didn't answer in time".into();
    }
    let mut deepest: &dyn std::error::Error = err;
    while let Some(source) = deepest.source() {
        deepest = source;
    }
    deepest.to_string()
}

impl Failure {
    /// The `error` event for it.
    pub fn event(self) -> Event {
        // Without a response, the server may be starting. A 500 is mostly about the request or
        // the model (it doesn't fit in memory, its template fails), so it would only fail again.
        let retryable = self
            .status
            .is_none_or(|status| matches!(status.as_u16(), 408 | 429 | 502 | 503 | 504));
        error_event(&self.message, retryable)
    }
}

/// An `error` event; one about a full context says what to do about it.
pub fn error_event(message: &str, retryable: bool) -> Event {
    let lower = message.to_lowercase();
    if lower.contains("context length") || lower.contains("context size") {
        return Event::error(
            format!(
                "{message}. The conversation, with the agent's instructions and tools, doesn't \
                 fit in the model's context: raise the context length in the Ollama provider's \
                 settings, or compact the conversation"
            ),
            false,
        );
    }
    Event::error(message, retryable)
}
