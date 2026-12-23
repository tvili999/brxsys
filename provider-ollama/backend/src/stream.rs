//! Ollama's answer, streamed as one JSON object a line, turned into the provider API's events:
//! text and thinking as they come, tool calls, which come complete, then the usage and the stop
//! reason, or an error.

use std::time::{SystemTime, UNIX_EPOCH};

use brxsys_provider_api::{Event, StopReason, Usage};
use serde_json::{Value, json};

use crate::ollama;

#[derive(Default)]
pub struct Reply {
    /// What came after the last complete line.
    buffer: Vec<u8>,
    /// How many tools it called.
    calls: usize,
}

impl Reply {
    pub fn push(&mut self, chunk: &[u8]) {
        self.buffer.extend_from_slice(chunk);
    }

    /// The events of the next complete line, if one has arrived; the last is `stop` or `error`
    /// when the answer ends. A line is only read once it's complete, so a UTF-8 sequence split
    /// between chunks is whole by then.
    pub fn next_events(&mut self) -> Option<Vec<Event>> {
        let end = self.buffer.iter().position(|&byte| byte == b'\n')?;
        let line: Vec<u8> = self.buffer.drain(..=end).collect();
        Some(match serde_json::from_slice(&line) {
            Ok(line) => self.read(&line),
            Err(_) => Vec::new(),
        })
    }

    fn read(&mut self, line: &Value) -> Vec<Event> {
        if let Some(error) = line["error"].as_str() {
            let message = format!("the Ollama server failed: {error}");
            return vec![ollama::error_event(&message, false)];
        }
        let mut events = Vec::new();
        let message = &line["message"];
        if let Some(thinking) = said(&message["thinking"]) {
            events.push(Event::Thinking { thinking });
        }
        if let Some(text) = said(&message["content"]) {
            events.push(Event::Text { text });
        }
        for call in message["tool_calls"].as_array().into_iter().flatten() {
            let input = &call["function"]["arguments"];
            events.push(Event::ToolUse {
                id: said(&call["id"]).unwrap_or_else(|| new_id(self.calls)),
                name: said(&call["function"]["name"]).unwrap_or_default(),
                input: if input.is_object() {
                    input.clone()
                } else {
                    json!({})
                },
            });
            self.calls += 1;
        }
        if line["done"] == true {
            let count = |key: &str| line[key].as_u64().unwrap_or(0);
            // The prompt's count includes what was still in memory from the last request.
            let cached = count("prompt_eval_cached_count");
            events.push(Event::Usage(Usage {
                input: count("prompt_eval_count").saturating_sub(cached),
                output: count("eval_count"),
                cache_read: cached,
                cache_write: 0,
            }));
            // A reply that calls tools ends with `stop` like any other.
            let reason = match line["done_reason"].as_str() {
                _ if self.calls > 0 => StopReason::ToolUse,
                Some("length") => StopReason::MaxTokens,
                _ => StopReason::EndTurn,
            };
            events.push(Event::Stop { reason });
        }
        events
    }
}

fn said(text: &Value) -> Option<String> {
    let text = text.as_str().filter(|text| !text.is_empty())?;
    Some(text.to_owned())
}

/// An id for a tool call of an older server, which gives none: unlike any other's in the
/// conversation.
fn new_id(index: usize) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!("call_{now:x}_{index}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(lines: &str, chunk: usize) -> Vec<Event> {
        let mut reply = Reply::default();
        let mut events = Vec::new();
        for chunk in lines.as_bytes().chunks(chunk) {
            reply.push(chunk);
            while let Some(more) = reply.next_events() {
                events.extend(more);
            }
        }
        events
    }

    #[test]
    fn reads_an_answer_in_any_chunks() {
        let lines = concat!(
            r#"{"message":{"role":"assistant","content":"","thinking":"hm"},"done":false}"#,
            "\n",
            r#"{"message":{"role":"assistant","content":"Szép idő."},"done":false}"#,
            "\n",
            r#"{"message":{"role":"assistant","content":""},"done":true,"done_reason":"stop","prompt_eval_count":30,"prompt_eval_cached_count":20,"eval_count":5}"#,
            "\n",
        );
        let expected = [
            Event::Thinking {
                thinking: "hm".into(),
            },
            Event::Text {
                text: "Szép idő.".into(),
            },
            Event::Usage(Usage {
                input: 10,
                output: 5,
                cache_read: 20,
                cache_write: 0,
            }),
            Event::Stop {
                reason: StopReason::EndTurn,
            },
        ];
        for chunk in [1, 7, 4096] {
            assert_eq!(read(lines, chunk), expected);
        }
    }

    #[test]
    fn a_reply_with_tool_calls_wants_their_results() {
        let lines = concat!(
            r#"{"message":{"content":"","tool_calls":[{"id":"call_1","function":{"index":0,"name":"a","arguments":{"x":1}}},{"function":{"name":"b","arguments":{}}}]},"done":false}"#,
            "\n",
            r#"{"message":{"content":"","tool_calls":[{"function":{"name":"b","arguments":{}}}]},"done":true,"done_reason":"stop"}"#,
            "\n",
        );
        let events = read(lines, 4096);
        let ids: Vec<_> = events
            .iter()
            .filter_map(|event| match event {
                Event::ToolUse { id, .. } => Some(id.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(ids.len(), 3);
        assert_eq!(ids[0], "call_1");
        assert!(ids[1] != ids[2] && !ids[1].is_empty());
        assert_eq!(
            events.last(),
            Some(&Event::Stop {
                reason: StopReason::ToolUse
            })
        );
    }

    #[test]
    fn ends_at_the_limit_or_with_an_error() {
        let limit = "{\"done\":true,\"done_reason\":\"length\"}\n";
        assert_eq!(
            read(limit, 4096).last(),
            Some(&Event::Stop {
                reason: StopReason::MaxTokens
            })
        );
        let events = read("{\"error\":\"the runner stopped\"}\n", 4096);
        assert_eq!(
            events,
            [Event::error(
                "the Ollama server failed: the runner stopped",
                false
            )]
        );
    }
}
