//! The provider API's model list (see `brxsys-provider-api`): the Claude models the pinned Claude
//! Code CLI can use with a subscription, with the effort levels its `--effort` takes. Until the
//! provider is signed in, it can't answer, so the list is empty.

use axum::{Json, Router, extract::State, routing::get};
use brxsys_provider_api::{Effort, MODELS_PATH, Model, ModelList};

use crate::AppState;

/// Every current model takes all five levels; the defaults are the models' own. The context
/// windows are in tokens: all five have a native 1M window in the pinned CLI, used with the plain
/// model id (no `[1m]` suffix or beta flag). The hints tell a model choosing between models (e.g.
/// for a subagent) what each is good for.
const MODELS: [(&str, &str, Effort, u64, &str); 5] = [
    (
        "claude-opus-5-6",
        "Claude Opus 5.6",
        Effort::Medium,
        1_000_000,
        "Strongest; slowest and costliest. For hard reasoning, design and tricky bugs.",
    ),
    // Kept so that sessions and pipeline steps set to it go on working.
    (
        "claude-opus-5-5",
        "Claude Opus 5.5",
        Effort::Medium,
        1_000_000,
        "Previous Opus. Use Claude Opus 5.6 instead unless you need to match older runs.",
    ),
    (
        "claude-sonnet-5-5",
        "Claude Sonnet 5.5",
        Effort::High,
        1_000_000,
        "Strong all-rounder, faster and cheaper than Opus. For most coding and everyday work.",
    ),
    (
        "claude-fable-5-1",
        "Claude Fable 5.1",
        Effort::High,
        1_000_000,
        "Made for writing. For stories, prose and text with a voice of its own.",
    ),
    (
        "claude-haiku-5-5",
        "Claude Haiku 5.5",
        Effort::Medium,
        1_000_000,
        "Quick and cheap. For simple, well-defined jobs such as lookups, summaries and sorting.",
    ),
];
/// The one marked small.
const SMALL: &str = "claude-haiku-5-5";

/// A model's name and effort levels, if it's one of the list.
pub fn find(id: &str) -> Option<(&'static str, &'static [Effort])> {
    MODELS
        .iter()
        .find(|(model, ..)| *model == id)
        .map(|&(_, name, ..)| (name, Effort::ALL.as_slice()))
}

pub fn router() -> Router<AppState> {
    Router::new().route(MODELS_PATH, get(list))
}

async fn list(State(state): State<AppState>) -> Json<ModelList> {
    Json(model_list(state.account.signed_in()))
}

fn model_list(signed_in: bool) -> ModelList {
    let models = if signed_in {
        MODELS
            .iter()
            .map(|&(id, name, default_effort, context_window, hint)| Model {
                id: id.into(),
                name: name.into(),
                efforts: Effort::ALL.to_vec(),
                default_effort: Some(default_effort),
                small: id == SMALL,
                context_window: Some(context_window),
                hint: Some(hint.into()),
                // Images in tool results reach Claude through the MCP bridge.
                vision: true,
            })
            .collect()
    } else {
        Vec::new()
    };
    ModelList {
        name: "Claude Code".into(),
        models,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_every_model_with_a_hint() {
        let list = model_list(true);
        assert_eq!(list.models.len(), MODELS.len());
        for model in &list.models {
            let hint = model.hint.as_deref().unwrap_or_default();
            assert!(!hint.trim().is_empty(), "{} has no hint", model.id);
        }
        let written = serde_json::to_value(&list).unwrap();
        assert!(written["models"][0]["hint"].is_string(), "{written}");
        assert!(list.models.iter().all(|model| model.vision));
        for model in &list.models {
            assert_eq!(model.context_window, Some(1_000_000), "{}", model.id);
        }
        assert_eq!(
            written["models"][0]["context_window"], 1_000_000,
            "{written}"
        );
        assert!(model_list(false).models.is_empty());
    }

    #[test]
    fn lists_the_newest_opus_first_and_keeps_the_previous_one() {
        let list = model_list(true);
        assert_eq!(list.models[0].id, "claude-opus-5-6");
        assert_eq!(list.models[0].name, "Claude Opus 5.6");
        assert_eq!(list.models[0].efforts, Effort::ALL.to_vec());
        assert_eq!(list.models[0].default_effort, Some(Effort::Medium));
        let previous = list
            .models
            .iter()
            .find(|model| model.id == "claude-opus-5-5")
            .expect("claude-opus-5-5 is still listed");
        assert!(
            previous
                .hint
                .as_deref()
                .unwrap_or_default()
                .contains("Use Claude Opus 5.6 instead"),
            "{:?}",
            previous.hint
        );
        // Both stay usable for sessions that pick them by id.
        assert_eq!(
            find("claude-opus-5-6").map(|(name, _)| name),
            Some("Claude Opus 5.6")
        );
        assert_eq!(
            find("claude-opus-5-5").map(|(name, _)| name),
            Some("Claude Opus 5.5")
        );
        let small: Vec<_> = list.models.iter().filter(|model| model.small).collect();
        assert_eq!(small.len(), 1);
        assert_eq!(small[0].id, "claude-haiku-5-5");
    }
}
