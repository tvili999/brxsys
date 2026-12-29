//! `POST /ai/v1/messages`: a conversation in, the reply out as events.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Effort;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MessagesRequest {
    /// One of the provider's models.
    pub model: String,
    /// One of the model's levels; its default when unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
    /// The whole conversation, oldest first, ending with the user's message: providers keep no
    /// state they need (see `session`).
    pub messages: Vec<Message>,
    /// Tools the model may call. A reply that calls some ends with `tool_use` events and the stop
    /// reason `tool_use`; the next request then carries the reply and a user message with a
    /// `tool_result` for each call.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<Tool>,
    /// The caller's id for this conversation. A provider may use it to continue where the last
    /// request left off, but must answer the same without it. The conversation may also go back:
    /// `messages` then has an earlier state of it, and goes on differently, e.g. with a note in place of
    /// finished work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// The `session` of the conversation this new one starts from (since 1.3): `messages` begins
    /// with that conversation, or an earlier state of it, and goes on differently. A provider may
    /// use it to reuse what the model has read there, but must answer the same without it, never
    /// changes the original, and doesn't wait for it: both may run at the same time.
    ///
    /// - It counts only until this `session` has its first answer. From then on the branch is a
    ///   conversation of its own.
    /// - The model, the system prompt and the tools must be the original's for its prompt cache to
    ///   be reused. The effort may differ.
    /// - `messages` is a conversation like any other, so when the original is in the middle of tool
    ///   calls, either it ends before them, or the message after them has a `tool_result` for each
    ///   (e.g. saying that the call is still running).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch_of: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Message {
    pub role: Role,
    pub content: Vec<ContentBlock>,
}

impl Message {
    /// The text blocks, joined by blank lines.
    pub fn text(&self) -> String {
        self.content
            .iter()
            .filter_map(|block| match block {
                ContentBlock::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

impl Message {
    /// The tool calls in it, in order.
    pub fn tool_uses(&self) -> impl Iterator<Item = (&str, &str, &Value)> {
        self.content.iter().filter_map(|block| match block {
            ContentBlock::ToolUse { id, name, input } => Some((id.as_str(), name.as_str(), input)),
            _ => None,
        })
    }

    /// The tool results in it, in order.
    pub fn tool_results(&self) -> impl Iterator<Item = (&str, &[ContentBlock], bool)> {
        self.content.iter().filter_map(|block| match block {
            ContentBlock::ToolResult {
                tool_use_id,
                content,
                is_error,
            } => Some((tool_use_id.as_str(), content.as_slice(), *is_error)),
            _ => None,
        })
    }
}

/// A piece of a message, shaped like Anthropic's: `{"type": "text", "text": "..."}`. User
/// messages hold text, images and tool results; assistant messages text, thinking and tool calls.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentBlock {
    Text {
        text: String,
    },
    /// The model's reasoning before a reply, as the provider shows it (it may be a summary, or
    /// empty). Passed back with the reply it belongs to; providers may ignore it.
    Thinking {
        thinking: String,
    },
    /// A call of one of the request's tools, in an assistant message.
    ToolUse {
        /// The provider's id for the call, unique in the conversation.
        id: String,
        name: String,
        /// An object, as the tool's `input_schema` describes.
        input: Value,
    },
    /// An image (since 1.1), in a user message or a tool result's content: `{"type": "image",
    /// "media_type": "image/png", "data": "<base64>"}`. PNG, JPEG, GIF or WebP. Sent only to models
    /// with [`vision`](crate::Model::vision).
    Image {
        /// `image/png`, `image/jpeg`, `image/gif` or `image/webp`.
        media_type: String,
        /// The image file's bytes, base64-encoded (standard alphabet, with padding).
        data: String,
    },
    /// What a tool call gave, in the user message after the call.
    ToolResult {
        tool_use_id: String,
        /// Text and image blocks, in order.
        content: Vec<ContentBlock>,
        /// Whether the call failed; the content says why.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        is_error: bool,
    },
    /// A kind from a newer version of the API.
    #[serde(other)]
    Unknown,
}

/// A tool the model may call.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Tool {
    pub name: String,
    pub description: String,
    /// JSON Schema of the tool's input.
    pub input_schema: Value,
}

/// One server-sent event of an answer; the SSE event name is its `type`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// More of the reply's text.
    Text { text: String },
    /// More of the reasoning.
    Thinking { thinking: String },
    /// A complete tool call, in the order of the reply. The answer then ends with the stop reason
    /// `tool_use`.
    ToolUse {
        id: String,
        name: String,
        input: Value,
    },
    /// Tokens the answer took, sent once before `stop`.
    Usage(Usage),
    /// The answer is complete; the last event.
    Stop { reason: StopReason },
    /// The answer failed; the last event. What came before it may be kept.
    Error {
        message: String,
        /// Whether trying again may work (e.g. an overload), unlike a revoked sign-in.
        retryable: bool,
        /// What failed, when the provider knows (since 1.2): callers may act on it, e.g. stop
        /// using a provider whose usage limit is reached. `None` from older providers, and for
        /// failures of no particular kind.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<ErrorKind>,
        /// For [`ErrorKind::UsageLimit`]: when the limit resets, in Unix seconds, if the provider
        /// knows (since 1.2).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resets_at: Option<u64>,
    },
    /// A kind from a newer version of the API.
    #[serde(other)]
    Unknown,
}

/// What an [`Event::Error`] was (since 1.2).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// The account's usage limit is reached (e.g. a subscription's 5-hour or weekly limit, or a
    /// spend limit): nothing will be answered until it resets, so trying again soon is pointless.
    /// Not an overload or a short rate limit, which are just `retryable`.
    UsageLimit,
    /// A kind from a newer revision.
    #[serde(other)]
    Unknown,
}

impl Event {
    /// An error of no particular kind.
    pub fn error(message: impl Into<String>, retryable: bool) -> Self {
        Self::Error {
            message: message.into(),
            retryable,
            kind: None,
            resets_at: None,
        }
    }

    /// The account's usage limit is reached: not retryable, until `resets_at` (Unix seconds).
    pub fn usage_limit(message: impl Into<String>, resets_at: Option<u64>) -> Self {
        Self::Error {
            message: message.into(),
            retryable: false,
            kind: Some(ErrorKind::UsageLimit),
            resets_at,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Text { .. } => "text",
            Self::Thinking { .. } => "thinking",
            Self::ToolUse { .. } => "tool_use",
            Self::Usage(_) => "usage",
            Self::Stop { .. } => "stop",
            Self::Error { .. } => "error",
            Self::Unknown => "unknown",
        }
    }

    /// Whether nothing comes after it.
    pub fn is_last(&self) -> bool {
        matches!(self, Self::Stop { .. } | Self::Error { .. })
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    #[serde(default)]
    pub cache_read: u64,
    #[serde(default)]
    pub cache_write: u64,
}

impl Usage {
    /// How much of the model's context the answer filled: the whole prompt, read from the cache or
    /// not, and the reply. Saturates rather than overflowing on absurd counts from a provider.
    pub fn context(&self) -> u64 {
        self.input
            .saturating_add(self.cache_read)
            .saturating_add(self.cache_write)
            .saturating_add(self.output)
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    EndTurn,
    /// The reply calls tools: their results are wanted next.
    ToolUse,
    MaxTokens,
    Refusal,
    #[serde(other)]
    Unknown,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reads_and_writes_the_wire_format() {
        let request: MessagesRequest = serde_json::from_value(json!({
            "model": "m",
            "effort": "high",
            "messages": [{"role": "user", "content": [
                {"type": "text", "text": "a"}, {"type": "document", "source": {}}, {"type": "text", "text": "b"}
            ]}],
        }))
        .unwrap();
        assert_eq!(request.effort, Some(Effort::High));
        assert_eq!(request.messages[0].content[1], ContentBlock::Unknown);
        assert_eq!(request.messages[0].content.len(), 3);
        assert_eq!(request.messages[0].text(), "a\n\nb");
        assert!(request.tools.is_empty() && request.session.is_none());
        assert_eq!(request.branch_of, None);
        assert!(serde_json::to_value(&request).unwrap().get("branch_of").is_none());

        let event = Event::Stop {
            reason: StopReason::EndTurn,
        };
        assert_eq!(
            serde_json::to_value(&event).unwrap(),
            json!({"type": "stop", "reason": "end_turn"})
        );
        let usage: Event =
            serde_json::from_value(json!({"type": "usage", "input": 1, "output": 2})).unwrap();
        assert_eq!(
            usage,
            Event::Usage(Usage {
                input: 1,
                output: 2,
                cache_read: 0,
                cache_write: 0
            })
        );
        let usage = Usage {
            input: 1,
            output: 2,
            cache_read: 30,
            cache_write: 400,
        };
        assert_eq!(usage.context(), 433);
        let huge = Usage {
            input: u64::MAX,
            output: 10,
            ..Usage::default()
        };
        assert_eq!(huge.context(), u64::MAX);
        let later: Event = serde_json::from_value(json!({"type": "citation", "id": "x"})).unwrap();
        assert_eq!(later, Event::Unknown);
    }

    #[test]
    fn reads_and_writes_error_kinds() {
        // A 1.1 error reads with no kind, and writes as it was.
        let old = json!({"type": "error", "message": "boom", "retryable": true});
        let event: Event = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(event, Event::error("boom", true));
        assert_eq!(serde_json::to_value(&event).unwrap(), old);

        let limit = Event::usage_limit("You've hit your limit", Some(1_765_390_800));
        assert_eq!(
            serde_json::to_value(&limit).unwrap(),
            json!({"type": "error", "message": "You've hit your limit", "retryable": false,
                   "kind": "usage_limit", "resets_at": 1_765_390_800u64})
        );
        assert!(limit.is_last());

        let later: Event = serde_json::from_value(
            json!({"type": "error", "message": "x", "retryable": false, "kind": "quota_moved"}),
        )
        .unwrap();
        assert!(matches!(
            later,
            Event::Error {
                kind: Some(ErrorKind::Unknown),
                ..
            }
        ));
    }

    #[test]
    fn reads_and_writes_tool_blocks() {
        let message: Message = serde_json::from_value(json!({"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "t1", "content": [{"type": "text", "text": "ok"}]},
            {"type": "tool_result", "tool_use_id": "t2", "content": [], "is_error": true},
        ]}))
        .unwrap();
        let results: Vec<_> = message
            .tool_results()
            .map(|(id, _, error)| (id, error))
            .collect();
        assert_eq!(results, [("t1", false), ("t2", true)]);
        assert_eq!(
            serde_json::to_value(&message.content[0]).unwrap(),
            json!({"type": "tool_result", "tool_use_id": "t1", "content": [{"type": "text", "text": "ok"}]})
        );
        let call: Event = serde_json::from_value(
            json!({"type": "tool_use", "id": "t1", "name": "x", "input": {"a": 1}}),
        )
        .unwrap();
        assert_eq!(call.name(), "tool_use");
        assert!(!call.is_last());
    }

    #[test]
    fn reads_and_writes_images() {
        let image = json!({"type": "image", "media_type": "image/png", "data": "iVBORw0KGgo="});
        let result = json!({"type": "tool_result", "tool_use_id": "t1", "content": [
            {"type": "text", "text": "a screenshot"}, image.clone(),
        ]});
        let message: Message = serde_json::from_value(
            json!({"role": "user", "content": [result.clone(), image.clone()]}),
        )
        .unwrap();
        let png = ContentBlock::Image {
            media_type: "image/png".into(),
            data: "iVBORw0KGgo=".into(),
        };
        let (_, content, _) = message.tool_results().next().unwrap();
        assert_eq!(content[1], png);
        assert_eq!(message.content[1], png);
        assert_eq!(message.text(), "");
        assert_eq!(serde_json::to_value(&message.content[0]).unwrap(), result);
        assert_eq!(serde_json::to_value(&png).unwrap(), image);
    }
}
