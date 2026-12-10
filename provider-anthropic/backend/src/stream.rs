//! The Messages API's answer, streamed as server-sent events, turned into the provider API's
//! events: text and thinking as they come, each tool call once it's complete, then the usage and
//! the stop reason, or an error.

use std::collections::BTreeMap;

use brxsys_provider_api::{Event, StopReason, Usage};
use serde_json::{Value, json};

use crate::anthropic;

/// One server-sent event: its name and its data.
#[derive(Debug, PartialEq)]
pub struct SseEvent {
    pub event: String,
    pub data: String,
}

/// Reads server-sent events out of a byte stream as it arrives, in any chunks.
#[derive(Default)]
pub struct Sse {
    /// What came after the last complete line.
    buffer: Vec<u8>,
    /// The event being read: its name and data lines so far.
    event: String,
    data: Vec<String>,
}

impl Sse {
    pub fn push(&mut self, chunk: &[u8]) {
        self.buffer.extend_from_slice(chunk);
    }

    /// The next complete event, if one has arrived. Comments (`: ...`), fields other than `event`
    /// and `data`, and blocks without data are skipped. A line is only read once it's complete,
    /// so a UTF-8 sequence split between chunks is whole by then.
    pub fn next_event(&mut self) -> Option<SseEvent> {
        while let Some(end) = self.buffer.iter().position(|&byte| byte == b'\n') {
            let line: Vec<u8> = self.buffer.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line);
            let line = line.trim_end_matches(['\n', '\r']);
            if line.is_empty() {
                let event = std::mem::take(&mut self.event);
                if !self.data.is_empty() {
                    let data = std::mem::take(&mut self.data).join("\n");
                    return Some(SseEvent { event, data });
                }
                continue;
            }
            let (field, value) = match line.split_once(':') {
                Some((field, value)) => (field, value.strip_prefix(' ').unwrap_or(value)),
                None => (line, ""),
            };
            match field {
                "event" => self.event = value.to_owned(),
                "data" => self.data.push(value.to_owned()),
                _ => {}
            }
        }
        None
    }
}

/// A reply as it streams: what's been said, and its blocks as the API wrote them, which is how
/// its thinking must be sent back (see `thinking.rs`).
#[derive(Default)]
pub struct Reply {
    /// The blocks being written, by index, with a tool call's input JSON so far.
    open: BTreeMap<u64, (Value, String)>,
    /// The complete blocks, in order.
    pub blocks: Vec<Value>,
    usage: Usage,
    stop_reason: Option<String>,
}

impl Reply {
    /// The events an API event makes; the last is `stop` or `error` when the answer ends.
    pub fn feed(&mut self, sse: &SseEvent) -> Vec<Event> {
        let Ok(event) = serde_json::from_str::<Value>(&sse.data) else {
            return Vec::new();
        };
        match event["type"].as_str() {
            Some("message_start") => {
                self.count(&event["message"]["usage"]);
                Vec::new()
            }
            Some("content_block_start") => self.start(&event),
            Some("content_block_delta") => self.delta(&event).into_iter().collect(),
            Some("content_block_stop") => self.stop(&event).into_iter().collect(),
            Some("message_delta") => {
                if let Some(reason) = event["delta"]["stop_reason"].as_str() {
                    self.stop_reason = Some(reason.to_owned());
                }
                // The counts are the answer's so far, not more of them.
                self.count(&event["usage"]);
                Vec::new()
            }
            Some("message_stop") => {
                let reason = match self.stop_reason.as_deref() {
                    Some("tool_use") => StopReason::ToolUse,
                    Some("max_tokens" | "model_context_window_exceeded") => StopReason::MaxTokens,
                    Some("refusal") => StopReason::Refusal,
                    // `end_turn`, `stop_sequence`, and `pause_turn`, which only server tools
                    // (none here) bring.
                    _ => StopReason::EndTurn,
                };
                vec![Event::Usage(self.usage), Event::Stop { reason }]
            }
            Some("error") => vec![anthropic::error_event(None, &event["error"], None)],
            // `ping`, and kinds from a newer version of the API.
            _ => Vec::new(),
        }
    }

    /// Takes the counts a `usage` object has.
    fn count(&mut self, usage: &Value) {
        let take = |key: &str, count: &mut u64| {
            if let Some(value) = usage[key].as_u64() {
                *count = value;
            }
        };
        take("input_tokens", &mut self.usage.input);
        take("output_tokens", &mut self.usage.output);
        take("cache_read_input_tokens", &mut self.usage.cache_read);
        take("cache_creation_input_tokens", &mut self.usage.cache_write);
    }

    fn start(&mut self, event: &Value) -> Vec<Event> {
        let Some(index) = event["index"].as_u64() else {
            return Vec::new();
        };
        let block = event["content_block"].clone();
        // A block normally starts empty and comes in deltas, but what it starts with counts.
        let said = match block["type"].as_str() {
            Some("text") => text_event(&block["text"]),
            Some("thinking") => thinking_event(&block["thinking"]),
            _ => None,
        };
        self.open.insert(index, (block, String::new()));
        said.into_iter().collect()
    }

    fn delta(&mut self, event: &Value) -> Option<Event> {
        let (block, input) = self.open.get_mut(&event["index"].as_u64()?)?;
        let delta = &event["delta"];
        let append = |block: &mut Value, key: &str, more: &Value| {
            let more = more.as_str().unwrap_or_default();
            let text = format!("{}{more}", block[key].as_str().unwrap_or_default());
            block[key] = Value::String(text);
        };
        match delta["type"].as_str()? {
            "text_delta" => {
                append(block, "text", &delta["text"]);
                text_event(&delta["text"])
            }
            "thinking_delta" => {
                append(block, "thinking", &delta["thinking"]);
                thinking_event(&delta["thinking"])
            }
            "signature_delta" => {
                append(block, "signature", &delta["signature"]);
                None
            }
            "input_json_delta" => {
                input.push_str(delta["partial_json"].as_str().unwrap_or_default());
                None
            }
            // e.g. `citations_delta`: nothing the agent shows.
            _ => None,
        }
    }

    /// A complete block: kept, and a tool call is sent with its input.
    fn stop(&mut self, event: &Value) -> Option<Event> {
        let (mut block, input) = self.open.remove(&event["index"].as_u64()?)?;
        let call = if block["type"] == "tool_use" {
            // Input that doesn't parse can't be called with; the tool says what's missing.
            let input = match input.trim() {
                "" => json!({}),
                input => serde_json::from_str(input).unwrap_or_else(|_| json!({})),
            };
            block["input"] = input.clone();
            Some(Event::ToolUse {
                id: block["id"].as_str().unwrap_or_default().to_owned(),
                name: block["name"].as_str().unwrap_or_default().to_owned(),
                input,
            })
        } else {
            None
        };
        self.blocks.push(block);
        call
    }
}

fn text_event(text: &Value) -> Option<Event> {
    let text = text.as_str().filter(|text| !text.is_empty())?;
    Some(Event::Text { text: text.into() })
}

/// Omitted thinking, and the signature's block, come as empty deltas: nothing to show.
fn thinking_event(thinking: &Value) -> Option<Event> {
    let thinking = thinking.as_str().filter(|thinking| !thinking.is_empty())?;
    Some(Event::Thinking {
        thinking: thinking.into(),
    })
}

#[cfg(test)]
mod tests {
    use brxsys_provider_api::ErrorKind;

    use super::*;

    /// The events of a whole stream, given as the API writes it.
    fn feed_all(reply: &mut Reply, stream: &str) -> Vec<Event> {
        let mut sse = Sse::default();
        sse.push(stream.as_bytes());
        let mut events = Vec::new();
        while let Some(event) = sse.next_event() {
            events.extend(reply.feed(&event));
        }
        events
    }

    fn sse(data: Value) -> String {
        format!(
            "event: {}\ndata: {data}\n\n",
            data["type"].as_str().unwrap()
        )
    }

    fn delta(index: u64, delta: Value) -> String {
        sse(json!({"type": "content_block_delta", "index": index, "delta": delta}))
    }

    #[test]
    fn reads_events_across_chunks() {
        let stream = "event: ping\ndata: {\"type\": \"ping\"}\n\n: comment\n\nid: 3\r\nevent: x\r\ndata: a\r\ndata:b\r\n\r\nevent: none\n\nevent: t\ndata: hé\n\n";
        let bytes = stream.as_bytes();
        let split = stream.find('é').unwrap() + 1;
        let mut sse = Sse::default();
        let mut events = Vec::new();
        for chunk in [&bytes[..9], &bytes[9..split], &bytes[split..]] {
            sse.push(chunk);
            while let Some(event) = sse.next_event() {
                events.push(event);
            }
        }
        let event = |event: &str, data: &str| SseEvent {
            event: event.into(),
            data: data.into(),
        };
        assert_eq!(
            events,
            [
                event("ping", "{\"type\": \"ping\"}"),
                event("x", "a\nb"),
                event("t", "hé"),
            ]
        );
    }

    #[test]
    fn streams_thinking_text_and_tool_calls() {
        let mut reply = Reply::default();
        let stream = [
            sse(json!({"type": "message_start", "message": {"id": "msg_1", "content": [], "usage": {"input_tokens": 10, "cache_read_input_tokens": 200, "cache_creation_input_tokens": 30, "output_tokens": 1}}})),
            sse(json!({"type": "content_block_start", "index": 0, "content_block": {"type": "thinking", "thinking": "", "signature": ""}})),
            delta(0, json!({"type": "thinking_delta", "thinking": "Let me "})),
            delta(0, json!({"type": "thinking_delta", "thinking": "look."})),
            delta(0, json!({"type": "signature_delta", "signature": "sig-1"})),
            sse(json!({"type": "content_block_stop", "index": 0})),
            sse(json!({"type": "ping"})),
            sse(json!({"type": "content_block_start", "index": 1, "content_block": {"type": "text", "text": ""}})),
            delta(1, json!({"type": "text_delta", "text": "Looking."})),
            sse(json!({"type": "content_block_stop", "index": 1})),
            sse(json!({"type": "content_block_start", "index": 2, "content_block": {"type": "redacted_thinking", "data": "opaque"}})),
            sse(json!({"type": "content_block_stop", "index": 2})),
            sse(json!({"type": "content_block_start", "index": 3, "content_block": {"type": "tool_use", "id": "toolu_1", "name": "shell", "input": {}}})),
            delta(3, json!({"type": "input_json_delta", "partial_json": "{\"command\":"})),
            delta(3, json!({"type": "input_json_delta", "partial_json": " \"ls\"}"})),
            sse(json!({"type": "content_block_stop", "index": 3})),
            sse(json!({"type": "content_block_start", "index": 4, "content_block": {"type": "tool_use", "id": "toolu_2", "name": "list", "input": {}}})),
            sse(json!({"type": "content_block_stop", "index": 4})),
            sse(json!({"type": "message_delta", "delta": {"stop_reason": "tool_use", "stop_sequence": null}, "usage": {"output_tokens": 42}})),
            sse(json!({"type": "message_stop"})),
        ]
        .concat();
        let events = feed_all(&mut reply, &stream);
        assert_eq!(
            events,
            [
                Event::Thinking {
                    thinking: "Let me ".into()
                },
                Event::Thinking {
                    thinking: "look.".into()
                },
                Event::Text {
                    text: "Looking.".into()
                },
                Event::ToolUse {
                    id: "toolu_1".into(),
                    name: "shell".into(),
                    input: json!({"command": "ls"})
                },
                Event::ToolUse {
                    id: "toolu_2".into(),
                    name: "list".into(),
                    input: json!({})
                },
                Event::Usage(Usage {
                    input: 10,
                    output: 42,
                    cache_read: 200,
                    cache_write: 30
                }),
                Event::Stop {
                    reason: StopReason::ToolUse
                },
            ]
        );
        // The blocks as the API wrote them, signatures and all, to send back.
        assert_eq!(
            reply.blocks,
            [
                json!({"type": "thinking", "thinking": "Let me look.", "signature": "sig-1"}),
                json!({"type": "text", "text": "Looking."}),
                json!({"type": "redacted_thinking", "data": "opaque"}),
                json!({"type": "tool_use", "id": "toolu_1", "name": "shell", "input": {"command": "ls"}}),
                json!({"type": "tool_use", "id": "toolu_2", "name": "list", "input": {}}),
            ]
        );
    }

    #[test]
    fn maps_stop_reasons() {
        for (api, reason) in [
            ("end_turn", StopReason::EndTurn),
            ("stop_sequence", StopReason::EndTurn),
            ("max_tokens", StopReason::MaxTokens),
            ("model_context_window_exceeded", StopReason::MaxTokens),
            ("refusal", StopReason::Refusal),
            ("something_new", StopReason::EndTurn),
        ] {
            let mut reply = Reply::default();
            let stream = [
                sse(json!({"type": "message_delta", "delta": {"stop_reason": api}, "usage": {"output_tokens": 1}})),
                sse(json!({"type": "message_stop"})),
            ]
            .concat();
            let events = feed_all(&mut reply, &stream);
            assert_eq!(events.last(), Some(&Event::Stop { reason }), "{api}");
        }
    }

    #[test]
    fn omitted_thinking_shows_nothing() {
        let mut reply = Reply::default();
        let stream = [
            sse(json!({"type": "content_block_start", "index": 0, "content_block": {"type": "thinking", "thinking": "", "signature": ""}})),
            delta(0, json!({"type": "thinking_delta", "thinking": ""})),
            delta(0, json!({"type": "signature_delta", "signature": "sig"})),
            sse(json!({"type": "content_block_stop", "index": 0})),
            sse(json!({"type": "some_new_event", "index": 0})),
        ]
        .concat();
        assert!(feed_all(&mut reply, &stream).is_empty());
        assert_eq!(
            reply.blocks,
            [json!({"type": "thinking", "thinking": "", "signature": "sig"})]
        );
    }

    #[test]
    fn reports_errors_in_the_stream() {
        let mut reply = Reply::default();
        let overloaded = sse(
            json!({"type": "error", "error": {"type": "overloaded_error", "message": "Overloaded"}}),
        );
        let events = feed_all(&mut reply, &overloaded);
        assert_eq!(
            events,
            [Event::error("the Anthropic API failed: Overloaded", true)]
        );
        let billing = sse(
            json!({"type": "error", "error": {"type": "billing_error", "message": "Your credit balance is too low"}}),
        );
        let events = feed_all(&mut reply, &billing);
        assert!(matches!(
            events[..],
            [Event::Error {
                kind: Some(ErrorKind::UsageLimit),
                retryable: false,
                ..
            }]
        ));
    }
}
