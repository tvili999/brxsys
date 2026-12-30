//! Conversations and their branches, with a stand-in for `claude` (`tests/claude.sh`).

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
    fork: String,
    effort: String,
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
                fork: field("fork"),
                effort: field("effort"),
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

/// A request of the session `branch`, a branch of `main`.
fn branch(messages: &[Value]) -> MessagesRequest {
    let mut request = request("branch", messages);
    request.effort = Some(brxsys_provider_api::Effort::Low);
    request.branch_of = Some("main".into());
    request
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

#[tokio::test]
async fn branches_an_idle_conversation() {
    let provider = Provider::new().await;
    provider.ask(request("main", &[user("one")])).await;
    let mut messages = vec![user("one"), reply("reply"), user("aside")];
    let events = provider.ask(branch(&messages)).await;
    assert!(stops(&events, StopReason::EndTurn));

    // The branch's second turn goes on with its own session, whether `branch_of` is still there.
    messages.extend([reply("reply"), user("aside two")]);
    provider.ask(branch(&messages)).await;
    // The original goes on without any of it.
    let main = [user("one"), reply("reply"), user("two")];
    provider.ask(request("main", &main)).await;

    let starts = provider.starts();
    let (main, aside) = (&starts[0].session, &starts[1].session);
    assert_ne!(main, aside);
    assert_eq!((&starts[1].fork, &*starts[1].effort), (main, "low"));
    assert_eq!((&starts[2].session, &*starts[2].fork), (aside, ""));
    assert_eq!((&starts[3].session, &*starts[3].fork), (main, ""));
    assert_eq!(
        provider.held(aside),
        [
            "user one",
            "assistant reply",
            "user aside",
            "assistant reply",
            "user aside two",
            "assistant reply",
        ]
    );
    assert_eq!(
        provider.held(main),
        ["user one", "assistant reply", "user two", "assistant reply"]
    );
}

#[tokio::test]
async fn branches_a_conversation_in_a_tool_call() {
    let provider = Provider::new().await;
    let events = provider.ask(request("main", &[user("USE_TOOL")])).await;
    assert!(stops(&events, StopReason::ToolUse));

    let running = json!({"role": "user", "content": [
        result("still running"), {"type": "text", "text": "aside"},
    ]});
    let mut messages = vec![user("USE_TOOL"), call(), running];
    let events = provider.ask(branch(&messages)).await;
    assert!(stops(&events, StopReason::EndTurn));
    messages.extend([reply("reply"), user("aside two")]);
    provider.ask(branch(&messages)).await;

    // The original's call gets its result, in the same process.
    provider.go_on();
    let done = json!({"role": "user", "content": [result("done")]});
    let main = [user("USE_TOOL"), call(), done];
    let events = provider.ask(request("main", &main)).await;
    assert!(stops(&events, StopReason::EndTurn));

    let starts = provider.starts();
    assert_eq!(starts.len(), 3);
    let (main, aside) = (&starts[0].session, &starts[1].session);
    assert_eq!(&starts[1].fork, main);
    assert_eq!((&starts[2].session, &*starts[2].fork), (aside, ""));
    let held = provider.held(aside);
    assert_eq!(held[..2], ["user USE_TOOL", "assistant calls t1"]);
    assert!(held[2].contains("<tool_call id=\"t1\" name=\"shell\">"));
    assert!(held[2].ends_with("<tool_result id=\"t1\"> still running </tool_result> aside"));
    assert_eq!(held[3..], ["assistant reply", "user aside two", "assistant reply"]);
    assert_eq!(
        provider.held(main),
        ["user USE_TOOL", "assistant calls t1", "user result of t1", "assistant reply"]
    );
}

#[tokio::test]
async fn branches_a_conversation_while_it_answers() {
    let provider = Provider::new().await;
    provider.ask(request("main", &[user("one")])).await;
    let main = [user("one"), reply("reply"), user("SLOWLY")];
    let mut answer = provider.start(request("main", &main));
    let half = answer.recv().await;
    assert!(matches!(half, Some(Event::Text { .. })), "{half:?}");

    // The half reply is in the original's session by now, but not in the branch.
    let messages = [user("one"), reply("reply"), user("aside")];
    provider.ask(branch(&messages)).await;
    // What the caller has of the turn that's going on is sent along.
    let messages = [user("one"), reply("reply"), user("two"), user("aside")];
    let mut second = branch(&messages);
    second.session = None;
    provider.ask(second).await;
    provider.go_on();
    assert!(stops(&rest(answer).await, StopReason::EndTurn));

    let starts = provider.starts();
    assert_eq!(starts[2].fork, starts[0].session);
    assert_eq!(starts[3].fork, starts[0].session);
    assert_eq!(
        provider.held(&starts[2].session),
        ["user one", "assistant reply", "user aside", "assistant reply"]
    );
    let held = provider.held(&starts[3].session);
    assert_eq!(held[..2], ["user one", "assistant reply"]);
    assert!(held[2].contains("<user> two </user>") && held[2].ends_with("aside"));
    assert_eq!(
        provider.held(&starts[0].session),
        [
            "user one",
            "assistant reply",
            "user SLOWLY",
            "assistant Half a reply,",
            "assistant reply",
        ]
    );
}

#[tokio::test]
async fn branches_from_an_earlier_point() {
    let provider = Provider::new().await;
    provider.ask(request("main", &[user("one")])).await;
    let mut messages = vec![user("one"), reply("reply"), user("two")];
    provider.ask(request("main", &messages)).await;
    messages[2] = user("instead of two");
    provider.ask(branch(&messages)).await;
    let starts = provider.starts();
    assert_eq!(starts[2].fork, starts[0].session);
    assert_eq!(
        provider.held(&starts[2].session),
        ["user one", "assistant reply", "user instead of two", "assistant reply"]
    );
}

#[tokio::test]
async fn starts_fresh_when_it_cant_branch() {
    let messages = [user("one"), reply("reply"), user("aside")];
    let fresh = |provider: &Provider, start: usize| {
        let start = &provider.starts()[start];
        let held = provider.held(&start.session);
        assert_eq!(start.fork, "");
        assert_eq!(held.len(), 2, "{held:?}");
        assert!(held[0].contains("<user> one </user> <assistant> reply </assistant>"));
    };

    // An original the provider doesn't know.
    let provider = Provider::new().await;
    let events = provider.ask(branch(&messages)).await;
    assert!(stops(&events, StopReason::EndTurn));
    fresh(&provider, 0);

    // One that went differently.
    let provider = Provider::new().await;
    provider.ask(request("main", &[user("another")])).await;
    provider.ask(branch(&messages)).await;
    fresh(&provider, 1);

    // One whose session Claude Code has lost: the fork fails, and the caller doesn't notice.
    let provider = Provider::new().await;
    provider.ask(request("main", &[user("one")])).await;
    let lost = provider.starts()[0].session.clone();
    std::fs::remove_file(provider.dir.join(&lost)).unwrap();
    let events = provider.ask(branch(&messages)).await;
    assert!(stops(&events, StopReason::EndTurn), "{events:?}");
    let starts = provider.starts();
    assert_eq!((&starts[1].fork, &starts[2].fork), (&lost, &lost));
    fresh(&provider, 3);
}

#[tokio::test]
async fn branches_once_the_original_is_written() {
    let provider = Provider::new().await;
    provider.ask(request("main", &[user("one")])).await;
    let main = provider.dir.join(&provider.starts()[0].session);
    let away = provider.dir.join("away");
    std::fs::rename(&main, &away).unwrap();
    let events = provider.start(branch(&[user("one"), reply("reply"), user("aside")]));
    let first_try = async {
        while provider.starts().len() < 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        // Until that one has looked for the session.
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    tokio::time::timeout(Duration::from_secs(5), first_try)
        .await
        .expect("a fork is tried");
    std::fs::rename(&away, &main).unwrap();
    assert!(stops(&rest(events).await, StopReason::EndTurn));
    let starts = provider.starts();
    assert_eq!(starts.len(), 3);
    assert_eq!(starts[2].fork, starts[0].session);
    assert_eq!(
        provider.held(&starts[2].session),
        ["user one", "assistant reply", "user aside", "assistant reply"]
    );
}

#[tokio::test]
async fn branches_again_after_a_failure() {
    let provider = Provider::new().await;
    provider.ask(request("main", &[user("one")])).await;
    // The API's failure is the caller's to see: the fork itself worked.
    let messages = [user("one"), reply("reply"), user("FAIL")];
    let events = provider.ask(branch(&messages)).await;
    assert_eq!(events, [Event::error("API Error: 529 Overloaded", true)]);
    let messages = [user("one"), reply("reply"), user("aside")];
    provider.ask(branch(&messages)).await;
    let starts = provider.starts();
    assert_eq!(starts.len(), 3);
    assert_eq!(starts[1].fork, starts[0].session);
    assert_eq!(starts[2].fork, starts[0].session);
}

/// The base of folded work is read from the session that has it, each time work after it is folded.
#[tokio::test]
async fn goes_back_to_an_earlier_point() {
    let provider = Provider::new().await;
    let base = [user("one"), reply("reply")];
    provider.ask(request("main", &base[..1])).await;
    provider.go_on();
    let mut messages = base.to_vec();
    for name in ["first", "second"] {
        let mut work = messages.clone();
        work.push(user(&format!("USE_TOOL {name}")));
        assert!(stops(&provider.ask(request("main", &work)).await, StopReason::ToolUse));
        work.extend([call(), json!({"role": "user", "content": [result("found")]})]);
        assert!(stops(&provider.ask(request("main", &work)).await, StopReason::EndTurn));
        // What came of the work takes its place.
        messages.extend([user(name), reply(&format!("answer of the {name}"))]);
    }
    messages.push(user("note, then the third"));
    provider.ask(request("main", &messages)).await;
    messages.extend([reply("reply"), user("fourth")]);
    provider.ask(request("main", &messages)).await;

    let starts = provider.starts();
    let main = &starts[0].session;
    let forks: Vec<_> = starts.iter().map(|start| &*start.fork).collect();
    assert_eq!(forks, ["", "", main, main, ""]);
    assert_eq!((&starts[1].session, &starts[4].session), (main, &starts[3].session));
    let held = provider.held(&starts[3].session);
    assert_eq!(held[..2], ["user one", "assistant reply"]);
    assert_eq!(held.len(), 6, "{held:?}");
    for part in ["how the conversation above went on", "<user> first </user> <assistant> answer of the first"] {
        assert!(held[2].contains(part), "{held:?}");
    }
    assert!(held[2].ends_with("</conversation>  note, then the third"), "{held:?}");
    assert_eq!(held[4], "user fourth");
}

#[tokio::test]
async fn goes_on_after_an_answer_that_was_cut_off() {
    let provider = Provider::new().await;
    provider.ask(request("main", &[user("one")])).await;
    let mut messages = vec![user("one"), reply("reply"), user("SLOWLY")];
    let mut events = provider.start(request("main", &messages));
    events.recv().await.unwrap();
    drop(events);
    provider.go_on();
    messages.extend([reply("Half a reply, "), user("two")]);
    provider.ask(request("main", &messages)).await;
    let starts = provider.starts();
    assert_eq!(starts[2].fork, starts[0].session);
    let held = provider.held(&starts[2].session);
    assert_eq!(held[..2], ["user one", "assistant reply"]);
    assert!(held[2].contains("<assistant> Half a reply,  </assistant>"), "{held:?}");
}

#[tokio::test]
async fn starts_fresh_when_its_session_is_gone() {
    let provider = Provider::new().await;
    provider.ask(request("main", &[user("one")])).await;
    let lost = provider.starts()[0].session.clone();
    std::fs::remove_file(provider.dir.join(&lost)).unwrap();
    // Going on with it.
    let mut messages = vec![user("one"), reply("reply"), user("two")];
    let events = provider.ask(request("main", &messages)).await;
    assert!(stops(&events, StopReason::EndTurn), "{events:?}");
    let starts = provider.starts();
    assert_eq!((starts.len(), &starts[1].session), (3, &lost));
    assert!(provider.held(&starts[2].session)[0].contains("<user> one </user>"));

    // Going back in it: the lost one isn't tried again.
    messages[2] = user("instead of two");
    let events = provider.ask(request("main", &messages)).await;
    assert!(stops(&events, StopReason::EndTurn), "{events:?}");
    let starts = provider.starts();
    assert_eq!((starts.len(), &*starts[3].fork), (4, ""));
}
