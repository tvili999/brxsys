//! Thinking to send back. A reply's thinking blocks carry a signature (or, redacted, only
//! encrypted data), and the API wants them back unchanged with the reply while its tool calls are
//! answered, but the agent keeps only their text. So the blocks of replies that call tools are
//! kept here, in memory, by the caller's `session` and the replies' tool call ids, and a reply the
//! agent sends back as it was said gets them again in their places.
//!
//! Thinking not kept here (the agent's own text of it, replies without tool calls, replies from
//! before a restart or from another provider) is left out, which the API allows: older thinking
//! may be dropped. Within the tool calls in progress it must be there, as the API continues the
//! reply it paused; when one of those replies has none kept, the request goes without any thinking
//! instead, which the API takes with adaptive thinking (no reply has to start with thinking).
//!
//! A branch of a session (the request's `branch_of`) starts with the thinking kept for the original,
//! so its common start is sent as the original's was, and read from the cache.
//!
//! The API checks that a thinking block's conversation before it hasn't changed (system prompt,
//! tools, earlier messages). When the agent changed them, the request is refused; it's then sent
//! again without the kept thinking, which is forgotten (see `messages.rs`).

use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
};

use brxsys_provider_api::{ContentBlock, Message, Role};
use serde_json::Value;

/// How much thinking is kept, in bytes of JSON, for all sessions together. Signatures are long, so
/// this is some hundreds of replies; the least recently used sessions lose their oldest first.
const MAX_BYTES: usize = 32 * 1024 * 1024;

#[derive(Default)]
pub struct Kept {
    store: Mutex<Store>,
}

#[derive(Default)]
struct Store {
    sessions: HashMap<String, Session>,
    bytes: usize,
    /// Counts uses, for which session was used last.
    clock: u64,
}

#[derive(Default)]
struct Session {
    used: u64,
    /// Oldest first. A branch shares its original's.
    replies: VecDeque<Arc<Reply>>,
}

struct Reply {
    /// Its tool calls' ids, in order: what finds it.
    calls: Vec<String>,
    /// All its blocks as the API wrote them.
    blocks: Vec<Value>,
    bytes: usize,
}

impl Kept {
    pub fn new() -> Arc<Self> {
        Arc::default()
    }

    /// Starts a new session with the original's thinking; one that's known already stays as it is.
    pub fn branch(&self, original: &str, session: &str) {
        let mut store = self.store.lock().unwrap();
        if store.sessions.contains_key(session) {
            return;
        }
        let Some(kept) = store.sessions.get(original) else {
            return;
        };
        let replies = kept.replies.clone();
        store.clock += 1;
        let used = store.clock;
        store
            .sessions
            .insert(session.to_owned(), Session { used, replies });
    }

    /// Keeps a complete reply's blocks if it calls tools and has thinking.
    pub fn keep(&self, session: &str, blocks: Vec<Value>) {
        let calls: Vec<String> = blocks
            .iter()
            .filter(|block| block["type"] == "tool_use")
            .filter_map(|block| block["id"].as_str().map(str::to_owned))
            .collect();
        if calls.is_empty() || !blocks.iter().any(is_thinking) {
            return;
        }
        let bytes = blocks.iter().map(|block| block.to_string().len()).sum();
        if bytes > MAX_BYTES {
            return;
        }
        let mut store = self.store.lock().unwrap();
        store.clock += 1;
        let used = store.clock;
        let kept = store.sessions.entry(session.to_owned()).or_default();
        kept.used = used;
        let same = kept.replies.iter().position(|reply| reply.calls == calls);
        let freed = same
            .and_then(|index| kept.replies.remove(index))
            .map_or(0, freed);
        kept.replies.push_back(Arc::new(Reply {
            calls,
            blocks,
            bytes,
        }));
        store.bytes = store.bytes - freed + bytes;
        store.evict();
    }

    /// The kept blocks for the conversation's replies, by the index of their message: the replies
    /// whose text and tool calls are as they were said. Empty when a reply among the tool calls in
    /// progress (after the user's last message without tool results) has none.
    pub fn recall(&self, session: &str, messages: &[Message]) -> HashMap<usize, Vec<Value>> {
        let mut found = HashMap::new();
        let mut store = self.store.lock().unwrap();
        store.clock += 1;
        let used = store.clock;
        let Some(kept) = store.sessions.get_mut(session) else {
            return found;
        };
        kept.used = used;
        // The user's last message without tool results: the tool calls after it are in progress.
        // One with results continues the reply before it, even with the user's words added.
        let turn = messages
            .iter()
            .rposition(|message| {
                message.role == Role::User && message.tool_results().next().is_none()
            })
            .unwrap_or(0);
        for (index, message) in messages.iter().enumerate() {
            if message.role != Role::Assistant || message.tool_uses().next().is_none() {
                continue;
            }
            let reply = kept
                .replies
                .iter()
                .find(|reply| {
                    reply
                        .calls
                        .iter()
                        .eq(message.tool_uses().map(|(id, ..)| id))
                })
                .filter(|reply| said_as(message, &reply.blocks));
            match reply {
                Some(reply) => {
                    found.insert(index, reply.blocks.clone());
                }
                None if index > turn => return HashMap::new(),
                None => {}
            }
        }
        found
    }

    /// Drops a session's thinking: the API refused it. The session stays known, so a branch doesn't
    /// get its original's again.
    pub fn forget(&self, session: &str) {
        let mut store = self.store.lock().unwrap();
        if let Some(kept) = store.sessions.get_mut(session) {
            let replies = std::mem::take(&mut kept.replies);
            store.bytes -= replies.into_iter().map(freed).sum::<usize>();
        }
    }
}

impl Store {
    /// Drops the oldest replies of the least recently used sessions until it fits.
    fn evict(&mut self) {
        while self.bytes > MAX_BYTES {
            let Some(session) = self
                .sessions
                .iter()
                .min_by_key(|(_, kept)| kept.used)
                .map(|(session, _)| session.clone())
            else {
                return;
            };
            let kept = self.sessions.get_mut(&session).expect("found");
            if let Some(reply) = kept.replies.pop_front() {
                self.bytes -= freed(reply);
            }
            if kept.replies.is_empty() {
                self.sessions.remove(&session);
            }
        }
    }
}

/// The bytes that dropping a session's reply frees: none while a branch or its original has it too.
fn freed(reply: Arc<Reply>) -> usize {
    Arc::into_inner(reply).map_or(0, |reply| reply.bytes)
}

fn is_thinking(block: &Value) -> bool {
    matches!(
        block["type"].as_str(),
        Some("thinking" | "redacted_thinking")
    )
}

/// Whether the agent's message is the reply the blocks are: the same text, however its blocks are
/// split, and the same tool calls. Its thinking is the agent's text of it, so it doesn't count.
fn said_as(message: &Message, blocks: &[Value]) -> bool {
    let text: String = message
        .content
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    let kept_text: String = blocks
        .iter()
        .filter(|block| block["type"] == "text")
        .filter_map(|block| block["text"].as_str())
        .collect();
    let kept_calls = blocks
        .iter()
        .filter(|block| block["type"] == "tool_use")
        .map(|block| (&block["id"], &block["name"], &block["input"]));
    text == kept_text
        && message
            .tool_uses()
            .map(|(id, name, input)| (Value::from(id), Value::from(name), input))
            .eq(kept_calls.map(|(id, name, input)| (id.clone(), name.clone(), input)))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn message(role: Role, content: Value) -> Message {
        serde_json::from_value(json!({"role": role, "content": content})).unwrap()
    }

    fn user(text: &str) -> Message {
        message(Role::User, json!([{"type": "text", "text": text}]))
    }

    fn results(ids: &[&str]) -> Message {
        let results: Vec<_> = ids
            .iter()
            .map(|id| json!({"type": "tool_result", "tool_use_id": id, "content": [{"type": "text", "text": "ok"}]}))
            .collect();
        message(Role::User, Value::Array(results))
    }

    /// The API's blocks of a reply that thinks, says `text` and calls `id`.
    fn api_reply(text: &str, id: &str) -> Vec<Value> {
        vec![
            json!({"type": "thinking", "thinking": "hm", "signature": format!("sig-{id}")}),
            json!({"type": "text", "text": text}),
            json!({"type": "tool_use", "id": id, "name": "shell", "input": {"command": "ls"}}),
        ]
    }

    /// The same reply as the agent sends it back.
    fn agent_reply(text: &str, id: &str) -> Message {
        message(
            Role::Assistant,
            json!([
                {"type": "thinking", "thinking": "hm"},
                {"type": "text", "text": text},
                {"type": "tool_use", "id": id, "name": "shell", "input": {"command": "ls"}},
            ]),
        )
    }

    #[test]
    fn gives_replies_their_thinking_back() {
        let kept = Kept::new();
        kept.keep("s", api_reply("Looking.", "t1"));
        kept.keep("s", api_reply("Again.", "t2"));
        // Nothing to keep: no tool calls, or no thinking.
        kept.keep(
            "s",
            vec![json!({"type": "thinking", "thinking": "", "signature": "x"})],
        );
        kept.keep(
            "s",
            vec![json!({"type": "tool_use", "id": "t9", "name": "x", "input": {}})],
        );
        assert_eq!(kept.store.lock().unwrap().sessions["s"].replies.len(), 2);

        let messages = [
            user("hi"),
            agent_reply("Looking.", "t1"),
            results(&["t1"]),
            agent_reply("Again.", "t2"),
            results(&["t2"]),
        ];
        let found = kept.recall("s", &messages);
        assert_eq!(found.len(), 2);
        assert_eq!(found[&1], api_reply("Looking.", "t1"));
        assert_eq!(found[&3], api_reply("Again.", "t2"));
        // Another session's conversation has none.
        assert!(kept.recall("other", &messages).is_empty());
    }

    #[test]
    fn gives_a_branch_the_originals_thinking() {
        let kept = Kept::new();
        kept.keep("s", api_reply("Looking.", "t1"));
        let bytes = kept.store.lock().unwrap().bytes;
        kept.branch("s", "branch");
        kept.branch("unknown", "other");
        // Shared, so it's counted once.
        assert_eq!(kept.store.lock().unwrap().bytes, bytes);
        let messages = [user("hi"), agent_reply("Looking.", "t1"), results(&["t1"])];
        assert_eq!(kept.recall("branch", &messages), kept.recall("s", &messages));
        assert_eq!(kept.recall("branch", &messages).len(), 1);
        assert!(kept.recall("other", &messages).is_empty());

        // What each says from here on is its own.
        kept.keep("branch", api_reply("Aside.", "b1"));
        kept.keep("s", api_reply("Again.", "t2"));
        let store = kept.store.lock().unwrap();
        let calls = |session: &str| -> Vec<_> {
            let replies = &store.sessions[session].replies;
            replies.iter().map(|reply| reply.calls[0].clone()).collect()
        };
        assert_eq!(calls("s"), ["t1", "t2"]);
        assert_eq!(calls("branch"), ["t1", "b1"]);
        drop(store);

        // What the API refuses the branch stays with the original, and doesn't come back.
        kept.forget("branch");
        kept.branch("s", "branch");
        assert!(kept.recall("branch", &messages).is_empty());
        assert_eq!(kept.recall("s", &messages).len(), 1);
        kept.forget("s");
        assert_eq!(kept.store.lock().unwrap().bytes, 0);
    }

    #[test]
    fn leaves_out_replies_that_changed() {
        let kept = Kept::new();
        kept.keep("s", api_reply("Looking.", "t1"));
        kept.keep("s", api_reply("Again.", "t2"));
        // The first reply, from before the user's last message, isn't as it was said: only its
        // thinking is left out.
        let messages = [
            user("hi"),
            agent_reply("Looking, edited.", "t1"),
            results(&["t1"]),
            user("go on"),
            agent_reply("Again.", "t2"),
            results(&["t2"]),
        ];
        let found = kept.recall("s", &messages);
        assert_eq!(found.keys().collect::<Vec<_>>(), [&4]);
    }

    #[test]
    fn sends_no_thinking_when_a_call_in_progress_has_none() {
        let kept = Kept::new();
        kept.keep("s", api_reply("Looking.", "t1"));
        // t2 came from elsewhere, e.g. another provider of the route, and its results are next.
        let messages = [
            user("hi"),
            agent_reply("Looking.", "t1"),
            results(&["t1"]),
            agent_reply("Again.", "t2"),
            results(&["t2"]),
        ];
        assert!(kept.recall("s", &messages).is_empty());

        // The user's words joined to the results don't end the tool calls.
        let mut joined = messages.to_vec();
        joined[4] = message(
            Role::User,
            json!([{"type": "tool_result", "tool_use_id": "t2", "content": []}, {"type": "text", "text": "and"}]),
        );
        assert!(kept.recall("s", &joined).is_empty());

        // Once the user has spoken again, the old one may be left out.
        let mut later = messages.to_vec();
        later.push(user("thanks"));
        assert_eq!(kept.recall("s", &later).keys().collect::<Vec<_>>(), [&1]);
    }

    #[test]
    fn forgets_and_stays_bounded() {
        let kept = Kept::new();
        kept.keep("s", api_reply("Looking.", "t1"));
        kept.forget("s");
        assert!(kept.store.lock().unwrap().sessions["s"].replies.is_empty());
        assert_eq!(kept.store.lock().unwrap().bytes, 0);

        // Replies of about a megabyte each: the oldest go first, in the session used least.
        let big = |id: &str| {
            let mut reply = api_reply("x", id);
            reply[0]["signature"] = Value::String("s".repeat(1024 * 1024));
            reply
        };
        for i in 0..20 {
            kept.keep("a", big(&format!("a{i}")));
        }
        kept.keep("b", big("b0"));
        for i in 20..40 {
            kept.keep("a", big(&format!("a{i}")));
        }
        let store = kept.store.lock().unwrap();
        assert!(store.bytes <= MAX_BYTES);
        let a = &store.sessions["a"].replies;
        assert_eq!(a.back().unwrap().calls, ["a39"]);
        assert!(a.front().unwrap().calls != ["a0"]);
        let total: usize = store
            .sessions
            .values()
            .flat_map(|kept| &kept.replies)
            .map(|reply| reply.bytes)
            .sum();
        assert_eq!(total, store.bytes);
    }
}
