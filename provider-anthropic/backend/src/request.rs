//! A provider API request as a Messages API request (`POST /v1/messages`, streamed).

use std::collections::HashMap;

use brxsys_provider_api::{ContentBlock, Message, MessagesRequest, Role};
use serde_json::{Value, json};

use crate::models::Spec;

/// The request's body. `kept` has the replies to send as the API wrote them, by the index of
/// their message, thinking included (see `thinking.rs`); other replies' thinking is left out.
pub fn body(request: &MessagesRequest, model: &Spec, kept: &HashMap<usize, Vec<Value>>) -> Value {
    let mut messages: Vec<Value> = Vec::new();
    for (index, message) in request.messages.iter().enumerate() {
        let content = match kept.get(&index) {
            Some(blocks) => blocks.clone(),
            None => blocks(message),
        };
        if content.is_empty() {
            continue;
        }
        let role = match message.role {
            Role::User => "user",
            Role::Assistant => "assistant",
        };
        // The API wants the roles to take turns: messages of the same role in a row are one.
        match messages.last_mut() {
            Some(last) if last["role"] == role => {
                let blocks = last["content"].as_array_mut().expect("an array");
                blocks.extend(content);
            }
            _ => messages.push(json!({ "role": role, "content": content })),
        }
    }
    // Tool results come first in a user message (the API's rule), e.g. when the user's next
    // message was joined to them.
    for message in &mut messages {
        if message["role"] == "user" {
            let blocks = message["content"].as_array_mut().expect("an array");
            blocks.sort_by_key(|block| block["type"] != "tool_result");
        }
    }

    let mut body = json!({
        "model": model.id,
        "max_tokens": model.max_tokens,
        "stream": true,
        "messages": messages,
        // Thinking is adaptive (the models' default, always on for most), shown as the API's
        // summary: by default the models return it empty.
        "thinking": { "type": "adaptive", "display": "summarized" },
        // The conversation is cached up to its end, and read back next time (automatic caching).
        "cache_control": { "type": "ephemeral" },
    });
    if let Some(effort) = request.effort {
        body["output_config"] = json!({ "effort": effort.as_str() });
    }
    // Tools come before the system prompt in what's cached, and they change less than the
    // conversation: a breakpoint after them keeps them cached when the conversation's isn't
    // found, e.g. after a compaction.
    let mut tools: Vec<Value> = request
        .tools
        .iter()
        .map(|tool| {
            json!({
                "name": tool.name,
                "description": tool.description,
                "input_schema": tool.input_schema,
            })
        })
        .collect();
    match request
        .system
        .as_deref()
        .filter(|system| !system.is_empty())
    {
        Some(system) => {
            body["system"] = json!([{
                "type": "text",
                "text": system,
                "cache_control": { "type": "ephemeral" },
            }]);
        }
        None => {
            if let Some(last) = tools.last_mut() {
                last["cache_control"] = json!({ "type": "ephemeral" });
            }
        }
    }
    if !tools.is_empty() {
        body["tools"] = Value::Array(tools);
    }
    body
}

/// A message's blocks as the API takes them, without thinking (the API needs its signature) and
/// blocks it doesn't know. Empty text is left out too, as the API refuses it.
fn blocks(message: &Message) -> Vec<Value> {
    message.content.iter().filter_map(block).collect()
}

fn block(block: &ContentBlock) -> Option<Value> {
    match block {
        ContentBlock::Text { text } if !text.is_empty() => {
            Some(json!({ "type": "text", "text": text }))
        }
        ContentBlock::Image { media_type, data } => Some(json!({
            "type": "image",
            "source": { "type": "base64", "media_type": media_type, "data": data },
        })),
        ContentBlock::ToolUse { id, name, input } => Some(json!({
            "type": "tool_use",
            "id": id,
            "name": name,
            // The API takes only an object.
            "input": if input.is_object() { input.clone() } else { json!({}) },
        })),
        ContentBlock::ToolResult {
            tool_use_id,
            content,
            is_error,
        } => {
            let mut result = json!({ "type": "tool_result", "tool_use_id": tool_use_id });
            let content: Vec<_> = content.iter().filter_map(result_block).collect();
            // Content is optional: a call can have given nothing.
            if !content.is_empty() {
                result["content"] = Value::Array(content);
            }
            if *is_error {
                result["is_error"] = json!(true);
            }
            Some(result)
        }
        ContentBlock::Text { .. } | ContentBlock::Thinking { .. } | ContentBlock::Unknown => None,
    }
}

/// What a tool result holds: text and images.
fn result_block(content: &ContentBlock) -> Option<Value> {
    match content {
        ContentBlock::Text { .. } | ContentBlock::Image { .. } => block(content),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use crate::models;

    use super::*;

    fn request(value: Value) -> MessagesRequest {
        serde_json::from_value(value).unwrap()
    }

    fn opus() -> &'static Spec {
        models::find("claude-opus-5-5").unwrap()
    }

    #[test]
    fn writes_a_conversation_with_tools() {
        let png = json!({"type": "image", "media_type": "image/png", "data": "iVBORw0KGgo="});
        let request = request(json!({
            "model": "claude-opus-5-5",
            "effort": "low",
            "system": "Be brief.",
            "tools": [{"name": "shell", "description": "Runs a command.", "input_schema": {"type": "object"}}],
            "session": "agent-session-1",
            "messages": [
                {"role": "user", "content": [{"type": "text", "text": "What's here?"}, png, {"type": "document"}]},
                {"role": "assistant", "content": [
                    {"type": "thinking", "thinking": "I'll look."},
                    {"type": "text", "text": ""},
                    {"type": "text", "text": "Looking."},
                    {"type": "tool_use", "id": "t1", "name": "shell", "input": {"command": "ls"}},
                ]},
                {"role": "user", "content": [
                    {"type": "tool_result", "tool_use_id": "t1", "content": [{"type": "text", "text": "a.png"}, png], "is_error": true},
                ]},
                {"role": "user", "content": [{"type": "text", "text": "And?"}]},
            ],
        }));
        let body = body(&request, opus(), &HashMap::new());
        let image = json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "iVBORw0KGgo="}});
        assert_eq!(
            body,
            json!({
                "model": "claude-opus-5-5",
                "max_tokens": 128_000,
                "stream": true,
                "thinking": {"type": "adaptive", "display": "summarized"},
                "cache_control": {"type": "ephemeral"},
                "output_config": {"effort": "low"},
                "system": [{"type": "text", "text": "Be brief.", "cache_control": {"type": "ephemeral"}}],
                "tools": [{"name": "shell", "description": "Runs a command.", "input_schema": {"type": "object"}}],
                "messages": [
                    {"role": "user", "content": [{"type": "text", "text": "What's here?"}, image]},
                    {"role": "assistant", "content": [
                        {"type": "text", "text": "Looking."},
                        {"type": "tool_use", "id": "t1", "name": "shell", "input": {"command": "ls"}},
                    ]},
                    {"role": "user", "content": [
                        {"type": "tool_result", "tool_use_id": "t1", "content": [{"type": "text", "text": "a.png"}, image], "is_error": true},
                        {"type": "text", "text": "And?"},
                    ]},
                ],
            })
        );
    }

    #[test]
    fn puts_kept_replies_and_results_in_place() {
        let request = request(json!({
            "model": "claude-haiku-5-5",
            "tools": [
                {"name": "a", "description": "A.", "input_schema": {"type": "object"}},
                {"name": "b", "description": "B.", "input_schema": {"type": "object"}},
            ],
            "messages": [
                {"role": "user", "content": [{"type": "text", "text": "Go."}]},
                {"role": "assistant", "content": [
                    {"type": "thinking", "thinking": "summary"},
                    {"type": "tool_use", "id": "t1", "name": "a", "input": "not an object"},
                ]},
                {"role": "user", "content": [
                    {"type": "text", "text": "Also this."},
                    {"type": "tool_result", "tool_use_id": "t1", "content": []},
                ]},
            ],
        }));
        let model = models::find("claude-haiku-5-5").unwrap();
        let plain = body(&request, model, &HashMap::new());
        // Without a system prompt, the cache breakpoint is on the tools; no effort, the model's.
        assert!(plain.get("system").is_none() && plain.get("output_config").is_none());
        assert_eq!(
            plain["tools"][1]["cache_control"],
            json!({"type": "ephemeral"})
        );
        assert!(plain["tools"][0].get("cache_control").is_none());
        assert_eq!(
            plain["messages"][1]["content"],
            json!([{"type": "tool_use", "id": "t1", "name": "a", "input": {}}])
        );
        assert_eq!(
            plain["messages"][2]["content"],
            json!([
                {"type": "tool_result", "tool_use_id": "t1"},
                {"type": "text", "text": "Also this."},
            ])
        );

        let reply = vec![
            json!({"type": "thinking", "thinking": "summary", "signature": "sig"}),
            json!({"type": "tool_use", "id": "t1", "name": "a", "input": {}}),
        ];
        let kept = HashMap::from([(1, reply.clone())]);
        let with_thinking = body(&request, model, &kept);
        assert_eq!(with_thinking["messages"][1]["content"], Value::Array(reply));
    }
}
