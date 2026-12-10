//! The provider API's model list (see `brxsys-provider-api`): the Claude models the Anthropic API
//! answers with, under the same ids as provider-claude-code's, so a route in the agent can pair a
//! subscription's model with the same one billed per token. Without an API key, it can't answer,
//! so the list is empty.

use axum::{Json, Router, extract::State, routing::get};
use brxsys_provider_api::{Effort, MODELS_PATH, Model, ModelList};

use crate::AppState;

/// A model the provider answers with.
pub struct Spec {
    pub id: &'static str,
    pub name: &'static str,
    /// The API's default effort for it (`output_config.effort` unset).
    pub default_effort: Effort,
    /// In tokens: the prompt and the reply together.
    pub context_window: u64,
    /// The most a reply may take, thinking included (`max_tokens`): the model's maximum, as the
    /// docs advise for agentic work. Output is billed as written, not by this limit, and it
    /// doesn't count against rate limits.
    pub max_tokens: u64,
    /// For a model choosing between models (e.g. for a subagent): what it's good for.
    pub hint: &'static str,
}

/// Every model takes all five effort levels; the defaults are the API's own. All four have a 1M
/// context window and 128K of output on the synchronous Messages API.
const MODELS: [Spec; 4] = [
    Spec {
        id: "claude-opus-5-5",
        name: "Claude Opus 5.5",
        default_effort: Effort::Medium,
        context_window: 1_000_000,
        max_tokens: 128_000,
        hint: "Strongest; slowest and costliest. For hard reasoning, design and tricky bugs.",
    },
    Spec {
        id: "claude-sonnet-5-5",
        name: "Claude Sonnet 5.5",
        default_effort: Effort::High,
        context_window: 1_000_000,
        max_tokens: 128_000,
        hint: "Strong all-rounder, faster and cheaper than Opus. For most coding and everyday work.",
    },
    Spec {
        id: "claude-fable-5-1",
        name: "Claude Fable 5.1",
        default_effort: Effort::High,
        context_window: 1_000_000,
        max_tokens: 128_000,
        hint: "Made for writing. For stories, prose and text with a voice of its own.",
    },
    Spec {
        id: "claude-haiku-5-5",
        name: "Claude Haiku 5.5",
        default_effort: Effort::Medium,
        context_window: 1_000_000,
        max_tokens: 128_000,
        hint: "Quick and cheap. For simple, well-defined jobs such as lookups, summaries and sorting.",
    },
];
/// The one marked small.
const SMALL: &str = "claude-haiku-5-5";

/// A model of the list, by id.
pub fn find(id: &str) -> Option<&'static Spec> {
    MODELS.iter().find(|model| model.id == id)
}

pub fn router() -> Router<AppState> {
    Router::new().route(MODELS_PATH, get(list))
}

async fn list(State(state): State<AppState>) -> Json<ModelList> {
    Json(model_list(state.account.has_key()))
}

fn model_list(has_key: bool) -> ModelList {
    let models = if has_key {
        MODELS
            .iter()
            .map(|model| Model {
                id: model.id.into(),
                name: model.name.into(),
                efforts: Effort::ALL.to_vec(),
                default_effort: Some(model.default_effort),
                small: model.id == SMALL,
                context_window: Some(model.context_window),
                hint: Some(model.hint.into()),
                // Every current model takes images.
                vision: true,
            })
            .collect()
    } else {
        Vec::new()
    };
    ModelList {
        name: "Anthropic API".into(),
        models,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_every_model_with_a_key() {
        let list = model_list(true);
        assert_eq!(list.models.len(), MODELS.len());
        for model in &list.models {
            let hint = model.hint.as_deref().unwrap_or_default();
            assert!(!hint.trim().is_empty(), "{} has no hint", model.id);
            assert_eq!(model.context_window, Some(1_000_000), "{}", model.id);
            assert!(model.vision, "{}", model.id);
            assert_eq!(model.efforts, Effort::ALL, "{}", model.id);
        }
        let small: Vec<_> = list.models.iter().filter(|model| model.small).collect();
        assert_eq!(small.len(), 1);
        assert_eq!(small[0].id, "claude-haiku-5-5");
        assert_eq!(find("claude-opus-5-5").unwrap().name, "Claude Opus 5.5");
        assert!(find("claude-opus-4").is_none());
        assert!(model_list(false).models.is_empty());
    }
}
