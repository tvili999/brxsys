//! The provider API's model list (see `brxsys-provider-api`): the models on the Ollama server that
//! can chat, as they are now. Without a server, or while it doesn't answer, the list is empty.

use std::time::Duration;

use axum::{Json, Router, extract::State, routing::get};
use brxsys_provider_api::{Effort, MODELS_PATH, Model, ModelList};
use futures_util::future::join_all;
use serde::Serialize;

use crate::{
    AppState,
    ollama::{Api, Failure, Show, Tag},
    server::Settings,
};

/// How long each of the two rounds of calls may take: the agent waits 5 s for the list.
const LIST_TIMEOUT: Duration = Duration::from_secs(2);

/// What the provider needs to know of a model.
#[derive(Debug, PartialEq)]
pub struct Spec {
    /// Ollama's name for it, with its tag.
    pub id: String,
    pub tools: bool,
    pub vision: bool,
    /// The thinking levels it takes that the provider API has too; empty when it only thinks or
    /// doesn't.
    pub efforts: Vec<Effort>,
    pub default_effort: Option<Effort>,
    /// How many tokens its context holds on this server; `None` until it's known, as Ollama picks
    /// by the free memory when it loads a model, unless told.
    pub context_window: Option<u64>,
    /// What to ask for (`num_ctx`), when it's set.
    pub num_ctx: Option<u64>,
    /// e.g. "8.0B"; empty when the server doesn't say.
    size: String,
    quantization: String,
    /// Whether it runs in Ollama's cloud.
    remote: bool,
}

impl Spec {
    /// `None` for a model that can't chat, e.g. an embedding model. `loaded` is the context length
    /// it's loaded with now.
    pub fn new(
        id: &str,
        show: Show,
        context_length: Option<u64>,
        loaded: Option<u64>,
    ) -> Option<Self> {
        let can = |what: &str| show.capabilities.iter().any(|can| can == what);
        // Servers that don't say what their models can do are old; the model may well chat.
        let unknown = show.capabilities.is_empty();
        if !unknown && !can("completion") {
            return None;
        }
        let remote = !show.remote_host.is_empty();
        let known = |length: u64| Some(length).filter(|length| *length > 0);
        // Under the architecture's name, e.g. `llama.context_length`.
        let maximum = show
            .model_info
            .get("general.architecture")
            .and_then(|architecture| architecture.as_str())
            .and_then(|name| show.model_info.get(&format!("{name}.context_length")))
            .and_then(|length| length.as_u64())
            .or_else(|| known(show.details.context_length));
        let num_ctx = context_length
            .filter(|_| !remote)
            .map(|length| length.min(maximum.unwrap_or(length)));
        let context_window = if remote {
            maximum
        } else {
            num_ctx
                .or_else(|| known(show.serving_context_length))
                .or_else(|| loaded.and_then(known))
                .or_else(|| parameter(&show.parameters, "num_ctx"))
        };
        let thinking = show.thinking.unwrap_or_default();
        let efforts: Vec<Effort> = Effort::ALL
            .into_iter()
            .filter(|effort| thinking.values.iter().any(|value| value == effort.as_str()))
            .collect();
        Some(Self {
            id: id.to_owned(),
            tools: unknown || can("tools"),
            vision: can("vision"),
            default_effort: thinking
                .default
                .as_str()
                .and_then(Effort::parse)
                .filter(|effort| efforts.contains(effort)),
            efforts,
            context_window,
            num_ctx,
            size: show.details.parameter_size,
            quantization: show.details.quantization_level,
            remote,
        })
    }

    /// For people: without the tag every model has by default.
    fn name(&self) -> &str {
        self.id.strip_suffix(":latest").unwrap_or(&self.id)
    }

    /// For a model choosing between models.
    fn hint(&self) -> String {
        let mut hint = if self.remote {
            "Runs in Ollama's cloud".to_owned()
        } else {
            "Runs on the user's own Ollama server, at no cost per token".to_owned()
        };
        if !self.size.is_empty() {
            hint.push_str(&format!("; {} parameters", self.size));
        }
        hint.push('.');
        if !self.tools {
            hint.push_str(" Can't use tools.");
        }
        hint
    }
}

/// A Modelfile parameter that's a count.
fn parameter(parameters: &str, name: &str) -> Option<u64> {
    parameters.lines().find_map(|line| {
        let (key, value) = line.split_once(char::is_whitespace)?;
        (key == name).then(|| value.trim().parse().ok()).flatten()
    })
}

/// The server's models that can chat, by name.
pub async fn available(
    api: &Api,
    settings: &Settings,
    timeout: Duration,
) -> Result<Vec<Spec>, Failure> {
    let address = &settings.address;
    let (tags, running) = tokio::join!(api.tags(address, timeout), api.running(address, timeout));
    // Only for their context length; servers without it do without.
    let running = &running.unwrap_or_default();
    let mut models: Vec<Spec> = join_all(tags?.into_iter().map(|tag| async move {
        let show = match api.show(address, &tag.name, timeout).await {
            Ok(show) => show,
            Err(failure) => {
                tracing::warn!(model = tag.name, reason = failure.message, "no details");
                from_tag(&tag)
            }
        };
        let loaded = running
            .iter()
            .find(|running| running.name == tag.name)
            .map(|running| running.context_length);
        Spec::new(&tag.name, show, settings.context_length, loaded)
    }))
    .await
    .into_iter()
    .flatten()
    .collect();
    models.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(models)
}

/// What the list alone says of a model.
fn from_tag(tag: &Tag) -> Show {
    Show {
        capabilities: tag.capabilities.clone(),
        details: tag.details.clone(),
        ..Show::default()
    }
}

/// A model on the settings page.
#[derive(Serialize)]
pub struct ModelView {
    name: String,
    size: String,
    quantization: String,
    context_window: Option<u64>,
    tools: bool,
    vision: bool,
}

pub fn view(model: &Spec) -> ModelView {
    ModelView {
        name: model.name().to_owned(),
        size: model.size.clone(),
        quantization: model.quantization.clone(),
        context_window: model.context_window,
        tools: model.tools,
        vision: model.vision,
    }
}

pub fn router() -> Router<AppState> {
    Router::new().route(MODELS_PATH, get(list))
}

async fn list(State(state): State<AppState>) -> Json<ModelList> {
    let models = match state.server.settings() {
        Some(settings) => available(&state.api, &settings, LIST_TIMEOUT)
            .await
            .unwrap_or_else(|failure| {
                tracing::warn!(reason = failure.message, "couldn't list the models");
                Vec::new()
            }),
        None => Vec::new(),
    };
    Json(ModelList {
        name: "Ollama".into(),
        models: models.iter().map(model).collect(),
    })
}

fn model(spec: &Spec) -> Model {
    Model {
        id: spec.id.clone(),
        name: spec.name().to_owned(),
        efforts: spec.efforts.clone(),
        default_effort: spec.default_effort,
        // None is: the agent then does its quick jobs with the session's own model, which is
        // loaded. Another one would have to be loaded for it, often in the first one's place.
        small: false,
        context_window: spec.context_window,
        hint: Some(spec.hint()),
        vision: spec.vision,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::tests::{FakeOllama, state_with};

    fn spec(show: Value, context_length: Option<u64>, loaded: Option<u64>) -> Option<Spec> {
        let show = serde_json::from_value(show).unwrap();
        Spec::new("m:latest", show, context_length, loaded)
    }

    fn llama(more: Value) -> Value {
        let mut show = json!({
            "capabilities": ["completion", "tools"],
            "model_info": {"general.architecture": "llama", "llama.context_length": 131_072},
        });
        for (key, value) in more.as_object().unwrap() {
            show[key] = value.clone();
        }
        show
    }

    #[test]
    fn knows_the_context_a_model_gets() {
        let window = |more: Value, set, loaded| {
            let spec = spec(llama(more), set, loaded).unwrap();
            (spec.context_window, spec.num_ctx)
        };
        // Set in the settings, up to what the model was made for.
        assert_eq!(
            window(json!({}), Some(32_768), Some(4096)),
            (Some(32_768), Some(32_768))
        );
        assert_eq!(
            window(json!({}), Some(1_000_000), None),
            (Some(131_072), Some(131_072))
        );
        // The server's own choice: said, seen when it's loaded, the Modelfile's, or not known.
        let serving = json!({"serving_context_length": 16_384});
        assert_eq!(window(serving, None, Some(4096)), (Some(16_384), None));
        assert_eq!(window(json!({}), None, Some(4096)), (Some(4096), None));
        let modelfile = json!({"parameters": "stop    \"x\"\nnum_ctx                        8192"});
        assert_eq!(window(modelfile, None, None), (Some(8192), None));
        assert_eq!(window(json!({}), None, None), (None, None));
        // The cloud gives a model all it has.
        let cloud = json!({"remote_host": "https://ollama.com"});
        assert_eq!(window(cloud, Some(8192), None), (Some(131_072), None));
    }

    #[test]
    fn knows_what_a_model_can_do() {
        assert!(spec(json!({"capabilities": ["embedding"]}), None, None).is_none());
        // An old server says nothing.
        let old = spec(json!({}), None, None).unwrap();
        assert!(old.tools && !old.vision && old.efforts.is_empty());
        assert_eq!(old.name(), "m");
        let plain = spec(
            json!({"capabilities": ["completion", "vision"]}),
            None,
            None,
        )
        .unwrap();
        assert!(!plain.tools && plain.vision);
        assert!(plain.hint().contains("Can't use tools"));
        // On or off isn't a level.
        let on_off = llama(json!({"thinking": {"values": [false, true], "default": true}}));
        let on_off = spec(on_off, None, None).unwrap();
        assert!(on_off.efforts.is_empty() && on_off.default_effort.is_none());
    }

    #[tokio::test]
    async fn lists_the_servers_chat_models() {
        let fake = FakeOllama::start().await;
        let (state, _dir) = state_with(&fake, None).await;
        let Json(list) = super::list(State(state.clone())).await;
        assert_eq!(list.name, "Ollama");
        let ids: Vec<_> = list.models.iter().map(|model| model.id.as_str()).collect();
        assert_eq!(ids, ["gpt-oss:20b", "llava:latest"]);
        let model = &list.models[0];
        assert_eq!(model.efforts, [Effort::Low, Effort::Medium, Effort::High]);
        assert_eq!(model.default_effort, Some(Effort::Medium));
        assert_eq!(model.context_window, Some(8192));
        assert!(!model.vision && !model.small);
        assert_eq!(list.models[1].name, "llava");
        assert!(list.models[1].vision);

        let (none, _dir) = crate::tests::state();
        assert!(super::list(State(none)).await.models.is_empty());
    }
}
