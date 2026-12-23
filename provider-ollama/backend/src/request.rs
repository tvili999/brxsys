//! A provider API request as an Ollama chat request (`POST /api/chat`, streamed).

use std::collections::HashMap;

use brxsys_provider_api::{ContentBlock, Message, MessagesRequest, Role};
use serde_json::{Value, json};

use crate::models::Spec;

pub fn body(request: &MessagesRequest, model: &Spec) -> Value {
    let mut messages = Vec::new();
    if let Some(system) = request
        .system
        .as_deref()
        .filter(|system| !system.is_empty())
    {
        messages.push(json!({ "role": "system", "content": system }));
    }
    // Results name the tool, which only the call says.
    let tools: HashMap<&str, &str> = request
        .messages
        .iter()
        .flat_map(Message::tool_uses)
        .map(|(id, name, _)| (id, name))
        .collect();
    for message in &request.messages {
        match message.role {
            Role::User => user(message, &tools, &mut messages),
            Role::Assistant => messages.extend(assistant(message)),
        }
    }

    let mut body = json!({
        "model": model.id,
        "messages": messages,
        "stream": true,
        // By default Ollama makes a conversation that's too long fit by dropping its oldest
        // messages without saying so, which the agent must hear of instead, to compact it.
        "truncate": false,
        "shift": false,
    });
    if let Some(num_ctx) = model.num_ctx {
        body["options"] = json!({ "num_ctx": num_ctx });
    }
    // Unset, a model thinks as it does by default.
    if let Some(effort) = request
        .effort
        .filter(|effort| model.efforts.contains(effort))
    {
        body["think"] = json!(effort.as_str());
    }
    // Ollama refuses tools for a model that can't use them; without, it can still chat.
    if model.tools && !request.tools.is_empty() {
        body["tools"] = request
            .tools
            .iter()
            .map(|tool| {
                json!({
                    "type": "function",
                    "function": {
                        "name": tool.name,
                        "description": tool.description,
                        "parameters": tool.input_schema,
                    },
                })
            })
            .collect();
    }
    body
}

/// A user message: a `tool` message for each tool result, then what the user said. The results'
/// images go with the latter, as many models take images only from the user.
fn user(message: &Message, tools: &HashMap<&str, &str>, messages: &mut Vec<Value>) {
    let mut images = Vec::new();
    for block in &message.content {
        let ContentBlock::ToolResult {
            tool_use_id,
            content,
            is_error,
        } = block
        else {
            continue;
        };
        let mut text = text(content);
        let found = self::images(content);
        if text.is_empty() {
            text = match found.len() {
                0 => "(no output)",
                _ => "(the images follow)",
            }
            .into();
        }
        images.extend(found);
        if *is_error {
            text = format!("Error: {text}");
        }
        let mut result = json!({ "role": "tool", "tool_call_id": tool_use_id, "content": text });
        if let Some(name) = tools.get(tool_use_id.as_str()) {
            result["tool_name"] = json!(name);
        }
        messages.push(result);
    }
    let mut said = text(&message.content);
    if said.is_empty() && !images.is_empty() {
        said = "The images from the tool results:".into();
    }
    images.extend(self::images(&message.content));
    if said.is_empty() && images.is_empty() {
        return;
    }
    let mut user = json!({ "role": "user", "content": said });
    if !images.is_empty() {
        user["images"] = json!(images);
    }
    messages.push(user);
}

/// A reply, with its thinking: a model's template keeps the thinking it wants, e.g. that of the
/// tool calls in progress.
fn assistant(message: &Message) -> Option<Value> {
    let said = text(&message.content);
    let thinking: Vec<&str> = message
        .content
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Thinking { thinking } if !thinking.is_empty() => Some(thinking.as_str()),
            _ => None,
        })
        .collect();
    let calls: Vec<Value> = message
        .tool_uses()
        .enumerate()
        .map(|(index, (id, name, input))| {
            // Ollama takes only an object.
            let input = if input.is_object() {
                input.clone()
            } else {
                json!({})
            };
            json!({ "id": id, "function": { "index": index, "name": name, "arguments": input } })
        })
        .collect();
    if said.is_empty() && calls.is_empty() {
        return None;
    }
    let mut reply = json!({ "role": "assistant", "content": said });
    if !thinking.is_empty() {
        reply["thinking"] = json!(thinking.join("\n\n"));
    }
    if !calls.is_empty() {
        reply["tool_calls"] = json!(calls);
    }
    Some(reply)
}

fn text(content: &[ContentBlock]) -> String {
    let texts: Vec<&str> = content
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Text { text } if !text.is_empty() => Some(text.as_str()),
            _ => None,
        })
        .collect();
    texts.join("\n\n")
}

fn images(content: &[ContentBlock]) -> Vec<&str> {
    content
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Image { data, .. } => Some(data.as_str()),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(show: Value, context_length: Option<u64>) -> Spec {
        Spec::new(
            "m:1b",
            serde_json::from_value(show).unwrap(),
            context_length,
            None,
        )
        .unwrap()
    }

    fn conversation() -> MessagesRequest {
        let png = json!({"type": "image", "media_type": "image/png", "data": "iVBORw0KGgo="});
        serde_json::from_value(json!({
            "model": "m:1b",
            "effort": "low",
            "system": "Be brief.",
            "tools": [{"name": "shell", "description": "Runs a command.", "input_schema": {"type": "object"}}],
            "messages": [
                {"role": "user", "content": [{"type": "text", "text": "What's here?"}, png, {"type": "document"}]},
                {"role": "assistant", "content": [
                    {"type": "thinking", "thinking": "I'll look."},
                    {"type": "text", "text": "Looking."},
                    {"type": "tool_use", "id": "t1", "name": "shell", "input": {"command": "ls"}},
                    {"type": "tool_use", "id": "t2", "name": "shell", "input": "odd"},
                ]},
                {"role": "user", "content": [
                    {"type": "tool_result", "tool_use_id": "t1", "content": [{"type": "text", "text": "a.png"}, png]},
                    {"type": "tool_result", "tool_use_id": "t2", "content": [], "is_error": true},
                ]},
                {"role": "assistant", "content": [{"type": "thinking", "thinking": "cut off"}]},
                {"role": "user", "content": [{"type": "text", "text": "And?"}]},
            ],
        }))
        .unwrap()
    }

    #[test]
    fn writes_a_conversation_with_tools() {
        let show = json!({
            "capabilities": ["completion", "tools", "vision", "thinking"],
            "thinking": {"values": ["low", "high"], "default": "high"},
        });
        assert_eq!(
            body(&conversation(), &model(show, Some(16_384))),
            json!({
                "model": "m:1b",
                "stream": true,
                "truncate": false,
                "shift": false,
                "think": "low",
                "options": {"num_ctx": 16_384},
                "tools": [{"type": "function", "function": {
                    "name": "shell", "description": "Runs a command.", "parameters": {"type": "object"},
                }}],
                "messages": [
                    {"role": "system", "content": "Be brief."},
                    {"role": "user", "content": "What's here?", "images": ["iVBORw0KGgo="]},
                    {"role": "assistant", "content": "Looking.", "thinking": "I'll look.", "tool_calls": [
                        {"id": "t1", "function": {"index": 0, "name": "shell", "arguments": {"command": "ls"}}},
                        {"id": "t2", "function": {"index": 1, "name": "shell", "arguments": {}}},
                    ]},
                    {"role": "tool", "tool_call_id": "t1", "tool_name": "shell", "content": "a.png"},
                    {"role": "tool", "tool_call_id": "t2", "tool_name": "shell", "content": "Error: (no output)"},
                    {"role": "user", "content": "The images from the tool results:", "images": ["iVBORw0KGgo="]},
                    {"role": "user", "content": "And?"},
                ],
            })
        );
    }

    #[test]
    fn asks_only_for_what_the_model_can_do() {
        let body = body(
            &conversation(),
            &model(json!({"capabilities": ["completion"]}), None),
        );
        for key in ["tools", "think", "options"] {
            assert!(body.get(key).is_none(), "{key}");
        }
    }
}
