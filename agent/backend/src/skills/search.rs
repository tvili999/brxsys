//! `skill_search`: a small agent that picks the skills for a task. It gets the task, as the
//! session's model wrote it, and the index (every skill's name and description, the agent's own
//! and the packages'), may open likely
//! skills with `skill_view`, and answers with the ones that fit and why. It runs on the session
//! provider's small model (else the session's own) at its lowest effort. Its calls aren't stored:
//! the session sees only the answer.

use std::{collections::HashSet, time::Duration};

use brxsys_provider_api::{ContentBlock, Event, Message, MessagesRequest, Role, Tool};
use brxsys_tool_api::ToolOutput;
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::Value;

use super::{NAME, Skill, definitions};
use crate::{
    providers::Providers,
    tools::{self, Caller, Toolset, Tools},
};

/// Rounds of opening skills before it must answer.
const MAX_ROUNDS: usize = 6;
const TIMEOUT: Duration = Duration::from_secs(5 * 60);
const MAX_PICKS: usize = 3;

const PROMPT: &str = "You find skills for an assistant. A skill is a written-down way of doing a \
kind of task. You get the task the assistant is about to do, and every skill's name and \
description. Pick the skills that would help with the task, at most 3, best first. When a \
description doesn't make clear whether a skill fits, read the skill with skill_view before you \
decide. Answer with only the picks, one per line, as `name: why it fits, in one short sentence`, \
with names exactly as listed. If none fits, answer `none`.";
const NONE: &str = "No skill fits this.";
const READ_THEM: &str = "Read them with skill_view before you start.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SearchInput {
    request: String,
}

/// Runs a search. Whatever goes wrong is its error.
pub async fn call(
    tools: &Tools,
    toolset: &Toolset,
    caller: &Caller<'_>,
    input: Value,
) -> ToolOutput {
    let input: SearchInput = match serde_json::from_value(input) {
        Ok(input) => input,
        Err(err) => return ToolOutput::error(format!("invalid input: {err}")),
    };
    let search = search(tools, toolset, caller, input.request.trim());
    match tokio::time::timeout(TIMEOUT, search).await {
        Ok(Ok(text)) => ToolOutput::text(text),
        Ok(Err(error)) => ToolOutput::error(error),
        Err(_) => ToolOutput::error("the search took too long"),
    }
}

async fn search(
    tools: &Tools,
    toolset: &Toolset,
    caller: &Caller<'_>,
    request: &str,
) -> Result<String, String> {
    let providers = tools.providers();
    if request.is_empty() {
        return Err("say what the task is".into());
    }
    let mut index = {
        let skills = tools.skills().clone();
        tokio::task::spawn_blocking(move || skills.index())
            .await
            .map_err(|err| format!("couldn't read the skills: {err}"))?
    };
    index.extend(toolset.package_skills());
    if index.is_empty() {
        return Ok("There are no skills yet.".into());
    }
    let model = providers
        .quick_model(caller.provider, caller.model)
        .await
        .ok_or_else(|| format!("{} has no model to search with now", caller.provider))?;

    let list: Vec<_> = index
        .iter()
        .map(|skill| format!("- {}: {}", skill.name, skill.description))
        .collect();
    let task = format!("The task: {request}\n\nThe skills:\n{}", list.join("\n"));
    let mut request = MessagesRequest {
        model: model.id,
        effort: model.efforts.first().copied(),
        system: Some(PROMPT.into()),
        messages: vec![Message {
            role: Role::User,
            content: vec![ContentBlock::Text { text: task }],
        }],
        tools: vec![view_tool()],
        // Lets the provider go on from one round to the next.
        session: Some(format!("agent-skill-search-{}", caller.session)),
        branch_of: None,
    };

    for _ in 0..MAX_ROUNDS {
        let reply = answer(providers, caller.provider, &request).await?;
        let calls: Vec<_> = reply
            .tool_uses()
            .map(|(id, _, input)| (id.to_owned(), input.clone()))
            .collect();
        if calls.is_empty() {
            return Ok(picks(&reply.text(), &index));
        }
        request.messages.push(reply);
        let mut results = Vec::new();
        for (id, input) in calls {
            let output = tools.view_skill(toolset, input).await;
            results.push(ContentBlock::ToolResult {
                tool_use_id: id,
                content: tools::text_content(&output),
                is_error: output.is_error,
            });
        }
        request.messages.push(Message {
            role: Role::User,
            content: results,
        });
    }
    Err("the search didn't come to an answer".into())
}

/// `skill_view`, as the search sees it.
fn view_tool() -> Tool {
    let view = definitions()
        .into_iter()
        .find(|tool| tool.name == "view")
        .expect("skills have a view tool");
    Tool {
        name: format!("{NAME}_view"),
        description: view.description,
        input_schema: view.input_schema,
    }
}

/// The provider's reply, whole.
async fn answer(
    providers: &Providers,
    provider: &str,
    request: &MessagesRequest,
) -> Result<Message, String> {
    let failed = |message: String| format!("the search failed: {message}");
    // An auto model answers with its tier for quick jobs.
    let (_, answer) = providers.answer(provider, request, None).await.map_err(failed)?;
    let mut answer = std::pin::pin!(answer);
    let mut content: Vec<ContentBlock> = Vec::new();
    while let Some(event) = answer.next().await {
        match (event, content.last_mut()) {
            (Event::Text { text }, Some(ContentBlock::Text { text: last })) => last.push_str(&text),
            (Event::Text { text }, _) => content.push(ContentBlock::Text { text }),
            (Event::Thinking { thinking }, Some(ContentBlock::Thinking { thinking: last })) => {
                last.push_str(&thinking);
            }
            (Event::Thinking { thinking }, _) => content.push(ContentBlock::Thinking { thinking }),
            (Event::ToolUse { id, name, input }, _) => {
                content.push(ContentBlock::ToolUse { id, name, input });
            }
            (Event::Error { message, .. }, _) => return Err(failed(message)),
            (Event::Stop { .. }, _) => break,
            (Event::Usage(_) | Event::Unknown, _) => {}
        }
    }
    Ok(Message {
        role: Role::Assistant,
        content,
    })
}

/// The answer's picks, as the session's model gets them: only skills that are there, each once.
fn picks(answer: &str, index: &[Skill]) -> String {
    let mut seen = HashSet::new();
    let picks: Vec<_> = answer
        .lines()
        .filter_map(|line| {
            let (name, why) = line.trim().trim_start_matches(['-', '*']).split_once(':')?;
            let name = name.trim().trim_matches('`');
            let known = index.iter().any(|skill| skill.name == name);
            (known && seen.insert(name.to_owned())).then(|| format!("- {name}: {}", why.trim()))
        })
        .take(MAX_PICKS)
        .collect();
    if picks.is_empty() {
        return NONE.into();
    }
    format!("{}\n\n{READ_THEM}", picks.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_known_picks() {
        let skill = |name: &str| Skill {
            name: name.into(),
            description: String::new(),
            pinned: false,
        };
        let index = [skill("deploy"), skill("daily-notes")];
        let answer = "- `deploy`: It deploys.\nmade-up: Nope.\ndeploy: Again.\ndaily-notes: Notes.";
        assert_eq!(
            picks(answer, &index),
            format!("- deploy: It deploys.\n- daily-notes: Notes.\n\n{READ_THEM}")
        );
        assert_eq!(picks("none", &index), NONE);
        assert_eq!(picks("I'd say made-up: it fits.", &index), NONE);
    }
}
