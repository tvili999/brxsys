//! Conversations, with a stand-in for `claude` (`tests/claude.sh`).

use std::{path::PathBuf, sync::Arc, time::Duration};

use brxsys_provider_api::{Event, MessagesRequest, StopReason};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::{account::Account, claude, mcp::Bridge};

struct Provider {
    account: Arc<Account>,
    sessions: Arc<claude::Sessions>,
    /// Where the stand-in keeps its sessions; removed in the end.
    dir: PathBuf,
}

impl Drop for Provider {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A start of the stand-in.
#[derive(Debug)]
struct Start {
    session: String,
}

impl Provider {
    async fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("pcc-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("token"), "a token").unwrap();
        let claude = concat!(env!("CARGO_MANIFEST_DIR"), "/src/tests/claude.sh");
        Self {
            account: Account::load(dir.join("token"), claude.into()),
            sessions: claude::Sessions::new(dir.clone(), Bridge::start().await.unwrap()),
            dir,
        }
    }

    /// Starts answering; the events come as they're sent.
    fn start(&self, request: MessagesRequest) -> mpsc::Receiver<Event> {
        let (tx, rx) = mpsc::channel(64);
        let (account, sessions) = (Arc::clone(&self.account), Arc::clone(&self.sessions));
        tokio::spawn(async move { claude::answer(&account, &sessions, request, tx).await });
        rx
    }

    /// The whole answer.
    async fn ask(&self, request: MessagesRequest) -> Vec<Event> {
        rest(self.start(request)).await
    }

    /// Lets the stand-in go on from where it waits.
    fn go_on(&self) {
        std::fs::write(self.dir.join("go-on"), "").unwrap();
    }

    fn starts(&self) -> Vec<Start> {
        let starts = std::fs::read_to_string(self.dir.join("starts")).unwrap();
        let start = |line: &str| {
            let field = |name: &str| {
                line.split(' ')
                    .find_map(|field| field.strip_prefix(name)?.strip_prefix('='))
                    .unwrap()
                    .to_owned()
            };
            Start {
                session: field("session"),
            }
        };
        starts.lines().map(start).collect()
    }

    /// The messages a session of the stand-in holds.
    fn held(&self, session: &str) -> Vec<String> {
        let held = std::fs::read_to_string(self.dir.join(session)).unwrap();
        held.lines()
            .map(|line| line.split_once(' ').unwrap().1.trim().to_owned())
            .collect()
    }
}

/// The events until the answer has ended for the provider too.
async fn rest(mut events: mpsc::Receiver<Event>) -> Vec<Event> {
    let all = async {
        let mut all = Vec::new();
        while let Some(event) = events.recv().await {
            all.push(event);
        }
        all
    };
    tokio::time::timeout(Duration::from_secs(10), all)
        .await
        .expect("the answer ends")
}

fn stops(events: &[Event], reason: StopReason) -> bool {
    events.last() == Some(&Event::Stop { reason })
}

fn user(text: &str) -> Value {
    json!({"role": "user", "content": [{"type": "text", "text": text}]})
}

fn reply(text: &str) -> Value {
    json!({"role": "assistant", "content": [{"type": "text", "text": text}]})
}

fn call() -> Value {
    json!({"role": "assistant", "content": [
        {"type": "tool_use", "id": "t1", "name": "shell", "input": {}},
    ]})
}

fn result(text: &str) -> Value {
    json!({"type": "tool_result", "tool_use_id": "t1", "content": [{"type": "text", "text": text}]})
}

fn request(session: &str, messages: &[Value]) -> MessagesRequest {
    serde_json::from_value(json!({
        "model": "claude-haiku-5-5",
        "effort": "high",
        "session": session,
        "messages": messages,
    }))
    .unwrap()
}

#[tokio::test]
async fn goes_on_with_its_session() {
    let provider = Provider::new().await;
    let events = provider.ask(request("main", &[user("one")])).await;
    assert!(stops(&events, StopReason::EndTurn));
    let messages = [user("one"), reply("reply"), user("two")];
    provider.ask(request("main", &messages)).await;
    // Edited, it's another conversation.
    let messages = [user("one"), reply("edited"), user("two")];
    provider.ask(request("main", &messages)).await;

    let starts = provider.starts();
    assert_eq!(starts[0].session, starts[1].session);
    assert_ne!(starts[0].session, starts[2].session);
    assert_eq!(
        provider.held(&starts[0].session),
        ["user one", "assistant reply", "user two", "assistant reply"]
    );
}

#[tokio::test]
async fn answers_the_tool_calls_it_waits_in() {
    let provider = Provider::new().await;
    let events = provider.ask(request("main", &[user("USE_TOOL")])).await;
    assert!(stops(&events, StopReason::ToolUse));
    provider.go_on();
    let done = json!({"role": "user", "content": [result("done")]});
    let messages = [user("USE_TOOL"), call(), done];
    let events = provider.ask(request("main", &messages)).await;
    assert!(stops(&events, StopReason::EndTurn));
    assert_eq!(provider.starts().len(), 1);
}
