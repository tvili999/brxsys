//! `/compact`: a run that replaces the conversation the model sees with a summary of it. The
//! session's model writes the summary from the conversation since the last one, written out as
//! text. It's stored as the user's message, marked (see [`MARKER`]), and from then on the model
//! gets the conversation from it on (see [`since_compaction`]). The messages before it stay, for
//! the page.
//!
//! A run that answers compacts the session by itself, too, when its context is nearly full (see
//! [`due`]): before each request to the model, between rounds of tool calls as well. Its summary is
//! marked with how full the context was ([`AUTO`]), and the run goes on from it. It keeps some
//! messages word for word after the summary ([`keep`]): the session's first one, the one the run
//! is working on, and those it hasn't answered yet.

use brxsys_provider_api::{ContentBlock, Event, Message as ProviderMessage, MessagesRequest, Role};
use futures_util::StreamExt;
use serde_json::{Value, json};

use super::{Context, Request, Run};
use crate::{
    attachments, folds, images,
    providers::Providers,
    sessions::{ContextChange, Message},
};

/// The field that marks a text block as a compaction's summary.
pub const MARKER: &str = "compaction";
/// The field that marks a summary as written by itself, with how full the context was, in percent.
const AUTO: &str = "auto";
/// How full the context may get, in percent of the model's window, before a run compacts it.
const AUTO_PERCENT: u64 = 80;
/// The window assumed for a model whose provider doesn't say: smaller than the current models',
/// so it compacts too early rather than too late.
const DEFAULT_WINDOW: u64 = 128_000;
/// The field that marks a text block a compaction by itself kept word for word after its summary,
/// with which kind of message it is: [`FIRST`], [`REQUEST`] or [`NEW`].
const KEPT: &str = "kept";
/// The session's first message.
const FIRST: &str = "first";
/// A message the run was working on when it compacted: summarised, and kept too.
const REQUEST: &str = "request";
/// A message newer than the summarised conversation, which the run answers.
const NEW: &str = "new";
/// How much of the model's window the kept messages may take together, in percent: what's left
/// is for the summary and the work that goes on, well below [`AUTO_PERCENT`].
const KEPT_PERCENT: u64 = 40;
/// Characters per token, to turn the window into characters: about right for English and code.
const CHARS_PER_TOKEN: u64 = 4;
/// Start the kept messages' blocks, so the model knows what they are.
const FIRST_LABEL: &str = "[The conversation's first message, as it was:]";
const REQUEST_LABEL: &str = "[The message you were working on when the conversation was \
compacted, as it was:]";
const NEW_LABEL: &str = "[A message that came after the summarised conversation, as it was:]";
/// How much of a tool call's input, and of its result, the summary is written from, in characters.
const MAX_INPUT: usize = 2_000;
const MAX_RESULT: usize = 2_000;

const PROMPT: &str = "You write the summary that replaces a conversation between a user and the \
brxsys agent, an assistant that works on the user's self-hosted system with tools. The agent goes \
on from your summary alone: the conversation is gone from its view. Write what it needs to go on \
as if nothing was lost: what the user wants and asked for, in their words where it matters; what \
was done and found, with the exact names, paths, commands, URLs, ids and versions; the files the \
user attached, each with its file id, as in its `[Attached file: ...]` line; the package UIs shown \
to the user, each with its `brx-ui:<id>`, what it asked and what they answered, or that it isn't \
answered yet; decisions and why; the user's preferences and corrections; what's in progress, what's left, and open questions. \
Leave out what no longer matters, such as dead ends that taught nothing. Never write out secrets \
such as passwords, tokens or keys. Answer with only the summary, in Markdown.";

/// Starts the stored summary, so the model knows what it is.
const HEADER: &str = "[This conversation was compacted. A summary of what came before, which \
you no longer see:]";
/// The same for a summary written by itself, in the middle of the work.
const AUTO_HEADER: &str = "[This conversation was compacted automatically, as the context was \
getting full. A summary of what came before, which you no longer see. Go on from where it \
stopped:]";
/// What a summary written by itself adds to the task.
const AUTO_TASK: &str = "The conversation is cut off in the middle of the agent's work, which goes \
on from your summary at once. End the summary with what the agent was doing and what it does \
next, including the user's last request if it isn't done yet. The conversation's first message, \
the message the agent is working on, and any message newer than this conversation follow your \
summary word for word: don't repeat them.";

/// Why a run compacts the session.
#[derive(Clone, Copy)]
pub(super) enum Trigger<'a> {
    /// `/compact`, with the user's instructions for the summary, if any.
    Command { instructions: Option<&'a str> },
    /// By itself: the context was this full, in percent.
    Auto { percent: u64 },
}

/// Whether the context is full enough that a run compacts it before its next request: how full,
/// in percent, if so. `used` is unknown until a reply says what it took, and after a compaction.
pub(super) fn due(used: Option<u64>, window: Option<u64>) -> Option<u64> {
    let used = u128::from(used?);
    let window = u128::from(window.unwrap_or(DEFAULT_WINDOW).max(1));
    let percent = used * 100 / window;
    (percent >= u128::from(AUTO_PERCENT)).then(|| u64::try_from(percent).unwrap_or(u64::MAX))
}

/// What a compaction by itself summarises, and what it keeps word for word after the summary: how
/// many of `messages` (the session's) it summarises, and the kept text blocks. `window` is the
/// model's, if known: the kept text takes at most [`KEPT_PERCENT`] of it.
///
/// It keeps
/// - the session's first message, which may say what the whole session is for (an automation
///   step's brief, with the token it reports with, which a summary leaves out);
/// - the messages the run is working on: those someone wrote (a user, or a package in their name;
///   not tool results) since the last finished reply, which a compaction between rounds of tool
///   calls summarises too, and those an earlier compaction of the same run kept;
/// - the messages the run answers: those after its last reply. These aren't summarised.
///
/// Only their text stays, with the lines of the files attached to them (see `attachments.rs`),
/// which aren't clipped.
pub(super) fn keep(messages: &[Message], window: Option<u64>) -> (usize, Vec<Value>) {
    let new = messages
        .iter()
        .rev()
        .take_while(|message| {
            message.role == "user" && !is_compaction(message) && is_written(message)
        })
        .count();
    let split = messages.len() - new;
    // The run (or the one a stop cut off) started after the last reply that called no tools.
    let run = messages[..split]
        .iter()
        .rposition(|message| message.role == "assistant" && !calls_tools(message))
        .map_or(0, |reply| reply + 1);
    let mut kept: Vec<(&str, &str, Written)> = Vec::new();
    // The first message is among the new ones only when nothing is summarised.
    if split > 0
        && let Some(first) = messages
            .first()
            .filter(|first| first.role == "user" && !is_compaction(first))
        && let Some(text) = text_of(first)
    {
        kept.push((FIRST, FIRST_LABEL, text));
    }
    // An earlier compaction in this run kept what it was working on: go on from the last one.
    let from = messages[run..split]
        .iter()
        .rposition(is_compaction)
        .map_or(run, |last| run + last);
    for (index, message) in messages.iter().enumerate().take(split).skip(from) {
        if is_compaction(message) {
            // What it kept, but the first message: the run is working on it still.
            let carried = message
                .content
                .as_array()
                .into_iter()
                .flatten()
                .filter(|block| block.get(KEPT).is_some_and(|kind| kind != FIRST))
                .filter_map(|block| block["text"].as_str())
                .map(|text| text.split_once("\n\n").map_or(text, |(_, text)| text));
            kept.extend(carried.map(|text| (REQUEST, REQUEST_LABEL, Written::text(text))));
        } else if index > 0
            && message.role == "user"
            && is_written(message)
            && let Some(text) = text_of(message)
        {
            kept.push((REQUEST, REQUEST_LABEL, text));
        }
    }
    kept.extend(
        messages[split..]
            .iter()
            .filter_map(text_of)
            .map(|text| (NEW, NEW_LABEL, text)),
    );
    let budget = window.unwrap_or(DEFAULT_WINDOW) * KEPT_PERCENT / 100 * CHARS_PER_TOKEN;
    let lengths: Vec<_> = kept
        .iter()
        .map(|(_, _, written)| written.text.chars().count())
        .collect();
    let shares = shares(&lengths, usize::try_from(budget).unwrap_or(usize::MAX));
    let kept = kept
        .into_iter()
        .zip(shares)
        .map(|((kind, label, written), share)| {
            let parts = [label.to_owned(), clip_middle(&written.text, share), written.files];
            let parts: Vec<_> = parts.into_iter().filter(|part| !part.is_empty()).collect();
            json!({ "type": "text", "text": parts.join("\n\n"), KEPT: kind })
        })
        .collect();
    (split, kept)
}

/// How many characters each of texts this long keeps of `budget` together: all of it when they
/// fit, else the short ones whole and the long ones an equal share of what's left.
fn shares(lengths: &[usize], budget: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..lengths.len()).collect();
    order.sort_by_key(|&index| lengths[index]);
    let mut shares = vec![0; lengths.len()];
    let mut left = budget;
    for (done, &index) in order.iter().enumerate() {
        let share = lengths[index].min(left / (lengths.len() - done));
        shares[index] = share;
        left -= share;
    }
    shares
}

/// Whether it's a reply that calls tools, which the run goes on from.
fn calls_tools(message: &Message) -> bool {
    message
        .content
        .as_array()
        .is_some_and(|blocks| blocks.iter().any(|block| block["type"] == "tool_use"))
}

/// Whether someone wrote it: text or attached files, no tool results, and not a note of folded work.
pub(super) fn is_written(message: &Message) -> bool {
    let blocks = message
        .content
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    blocks
        .iter()
        .any(|block| block["type"] == "text" || attachments::is_file(block))
        && !blocks
            .iter()
            .any(|block| block["type"] == "tool_result" || block.get(folds::MARKER).is_some())
}

/// What someone wrote in a message: its text, and the lines of the files attached to it.
struct Written {
    text: String,
    files: String,
}

impl Written {
    fn text(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            files: String::new(),
        }
    }
}

/// The message's text and files, if it has any.
fn text_of(message: &Message) -> Option<Written> {
    let blocks = message.content.as_array().map(Vec::as_slice).unwrap_or_default();
    let text: Vec<_> = blocks
        .iter()
        .filter(|block| block["type"] == "text")
        .filter_map(|block| block["text"].as_str())
        .filter(|text| !text.trim().is_empty())
        .collect();
    let files: Vec<_> = blocks.iter().filter_map(attachments::line).collect();
    (!text.is_empty() || !files.is_empty()).then(|| Written {
        text: text.join("\n\n"),
        files: files.join("\n"),
    })
}

/// The conversation from the last compaction's summary on: what the model gets.
pub fn since_compaction(messages: &[Message]) -> &[Message] {
    let start = messages.iter().rposition(is_compaction).unwrap_or(0);
    &messages[start..]
}

/// Whether there's anything to compact: something said since the last summary.
pub fn has_news(messages: &[Message]) -> bool {
    since_compaction(messages)
        .iter()
        .any(|message| !is_compaction(message))
}

/// Whether it holds the summary of a compaction.
pub fn is_compaction(message: &Message) -> bool {
    message.content.as_array().is_some_and(|blocks| {
        blocks
            .iter()
            .any(|block| block.get(MARKER).and_then(Value::as_bool) == Some(true))
    })
}

impl Run {
    /// Writes and stores the summary of `messages`, the session's, followed by the `kept` blocks
    /// (see [`keep`]). Returns why it failed, if it did; nothing is stored then, and nothing when
    /// it's stopped.
    pub(super) async fn compact(
        &self,
        context: &Context,
        request: &Request,
        messages: &[Message],
        kept: Vec<Value>,
        trigger: Trigger<'_>,
    ) -> Option<String> {
        let transcript = transcript(since_compaction(messages));
        if transcript.is_empty() {
            return Some("there's nothing to compact yet".into());
        }
        let mut task = format!("The conversation:\n\n{transcript}");
        match trigger {
            Trigger::Command {
                instructions: Some(instructions),
            } => task.push_str(&format!(
                "\n\nThe user's instructions for this summary: {instructions}"
            )),
            Trigger::Command { instructions: None } => {}
            Trigger::Auto { .. } => task.push_str(&format!("\n\n{AUTO_TASK}")),
        }
        let body = MessagesRequest {
            model: request.model.clone(),
            effort: request.effort,
            system: Some(PROMPT.into()),
            messages: vec![ProviderMessage {
                role: Role::User,
                content: vec![ContentBlock::Text { text: task }],
            }],
            tools: Vec::new(),
            // A one-off: nothing for the provider to continue.
            session: None,
            branch_of: None,
        };
        let summary = tokio::select! {
            summary = summarize(&context.providers, &request.provider, &body) => summary,
            // Dropping the answer closes the connection, which stops the provider.
            () = self.stopped() => return None,
        };
        let summary = match summary {
            Ok(summary) if !summary.trim().is_empty() => summary,
            Ok(_) => return Some("the model wrote an empty summary".into()),
            Err(error) => return Some(error),
        };
        let header = match trigger {
            Trigger::Command { .. } => HEADER,
            Trigger::Auto { .. } => AUTO_HEADER,
        };
        let mut block = json!({
            "type": "text",
            "text": format!("{header}\n\n{}", summary.trim()),
            MARKER: true,
        });
        if let Trigger::Auto { percent } = trigger {
            block[AUTO] = json!(percent);
        }
        let content = Value::Array([vec![block], kept].concat());
        // The model sees the summary instead of what it had: what was measured is out of date.
        let cleared = ContextChange::Cleared;
        self.store_content(&context.db, request.session, "user", &content, cleared, None)
            .await
            .err()
    }
}

/// The provider's answer's text, whole.
async fn summarize(
    providers: &Providers,
    provider: &str,
    request: &MessagesRequest,
) -> Result<String, String> {
    let failed = |message: String| format!("the summary failed: {message}");
    // An auto model answers with its tier for quick jobs.
    let (_, answer) = providers.answer(provider, request, None).await.map_err(failed)?;
    let mut answer = std::pin::pin!(answer);
    let mut summary = String::new();
    while let Some(event) = answer.next().await {
        match event {
            Event::Text { text } => summary.push_str(&text),
            Event::Error { message, .. } => return Err(failed(message)),
            Event::Stop { .. } => break,
            _ => {}
        }
    }
    Ok(summary)
}

/// The conversation as text: who said what, and the tool calls with their results, clipped.
/// Reasoning is left out.
fn transcript(messages: &[Message]) -> String {
    let mut parts = Vec::new();
    for message in messages {
        let assistant = message.role == "assistant";
        for block in message.content.as_array().into_iter().flatten() {
            let part = match block["type"].as_str() {
                Some("text") => {
                    let text = block["text"].as_str().unwrap_or_default().trim();
                    if text.is_empty() {
                        continue;
                    }
                    if block.get(MARKER).is_some() || block.get(folds::MARKER).is_some() {
                        text.to_owned()
                    } else if assistant {
                        format!("Agent: {text}")
                    } else {
                        format!("User: {text}")
                    }
                }
                Some("tool_use") => format!(
                    "Agent called {}: {}",
                    block["name"].as_str().unwrap_or("a tool"),
                    clip(&block["input"].to_string(), MAX_INPUT)
                ),
                // Nor are attached files: the summary keeps their lines, with their ids.
                Some("file") => format!("User: {}", attachments::line(block).unwrap_or_default()),
                // Images aren't summarised: they stay in the file store, by id.
                Some("image") => {
                    let who = if assistant { "Agent" } else { "User" };
                    format!("{who}: {}", images::placeholder(block).unwrap_or_default())
                }
                Some("tool_result") => {
                    let text: Vec<_> = block["content"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|block| {
                            block["text"]
                                .as_str()
                                .map(str::to_owned)
                                .or_else(|| images::placeholder(block))
                        })
                        .collect();
                    let label = if block["is_error"].as_bool() == Some(true) {
                        "Error"
                    } else {
                        "Result"
                    };
                    format!("{label}: {}", clip(&text.join("\n"), MAX_RESULT))
                }
                _ => continue,
            };
            parts.push(part);
        }
    }
    parts.join("\n\n")
}

/// The text, or its start and its end when it's longer than `max` characters, saying how much was
/// left out between them.
fn clip_middle(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.to_owned();
    }
    let half = max / 2;
    let head: String = text.chars().take(half).collect();
    let tail: String = text.chars().skip(count - half).collect();
    format!(
        "{head}\n\n[… {} characters left out …]\n\n{tail}",
        count - 2 * half
    )
}

/// The start of the text, at most `max` characters, saying how much was left out.
pub(super) fn clip(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => {
            let left = text[end..].chars().count();
            format!("{}… [{left} more characters]", &text[..end])
        }
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(role: &str, content: Value) -> Message {
        serde_json::from_value(
            json!({ "id": 0, "role": role, "content": content, "created_at": "" }),
        )
        .unwrap()
    }

    fn summary() -> Message {
        message(
            "user",
            json!([{ "type": "text", "text": "[summary] S", MARKER: true }]),
        )
    }

    #[test]
    fn starts_at_the_last_summary() {
        let hi = message("user", json!([{ "type": "text", "text": "hi" }]));
        let reply = message("assistant", json!([{ "type": "text", "text": "hello" }]));
        assert_eq!(since_compaction(&[hi.clone(), reply.clone()]).len(), 2);
        let messages = [hi.clone(), reply.clone(), summary(), hi.clone()];
        let since = since_compaction(&messages);
        assert_eq!(since.len(), 2);
        assert!(is_compaction(&since[0]));
        assert!(has_news(&messages));
        assert!(!has_news(&[hi, reply, summary()]));
        assert!(!has_news(&[]));
    }

    #[test]
    fn writes_out_the_conversation() {
        let long = "x".repeat(MAX_RESULT + 5);
        let messages = [
            summary(),
            message("user", json!([{ "type": "text", "text": "list it" }])),
            message(
                "assistant",
                json!([
                    { "type": "thinking", "thinking": "hidden" },
                    { "type": "text", "text": "Listing." },
                    { "type": "tool_use", "id": "t", "name": "shared_list", "input": { "path": "/shared" } },
                ]),
            ),
            message(
                "user",
                json!([{ "type": "tool_result", "tool_use_id": "t", "content": [{ "type": "text", "text": long }], "is_error": true }]),
            ),
        ];
        let text = transcript(&messages);
        assert!(text.starts_with("[summary] S\n\nUser: list it\n\nAgent: Listing.\n\n"));
        assert!(text.contains(r#"Agent called shared_list: {"path":"/shared"}"#));
        assert!(text.ends_with("… [5 more characters]"));
        assert!(text.contains("Error: xxx"));
        assert!(!text.contains("hidden"));
    }

    #[test]
    fn writes_images_as_their_file_ids() {
        let image = json!({ "type": "image", "file_id": "f1", "media_type": "image/png", "width": 8, "height": 8 });
        let messages = [
            message(
                "user",
                json!([{ "type": "tool_result", "tool_use_id": "t", "content": [
                    { "type": "text", "text": "the page" }, image.clone(),
                ] }]),
            ),
            message("user", json!([image])),
        ];
        assert_eq!(
            transcript(&messages),
            "Result: the page\n[image: f1]\n\nUser: [image: f1]"
        );
    }

    #[test]
    fn keeps_the_lines_of_attached_files() {
        let file = json!({ "type": "file", "file_id": "f1", "filename": "a.pdf", "content_type": "application/pdf", "size": 10 });
        let line = "[Attached file: a.pdf (application/pdf, 10 B), file id f1]";
        let with_text = message("user", json!([{ "type": "text", "text": "edit this" }, file.clone()]));
        let only_file = message("user", json!([file]));
        assert_eq!(
            transcript(&[with_text.clone(), only_file.clone()]),
            format!("User: edit this\n\nUser: {line}\n\nUser: {line}")
        );
        // A message with only files is new too, and kept with its lines.
        let (split, kept) = keep(&[with_text, only_file], None);
        assert_eq!(split, 0);
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[0]["text"], format!("{NEW_LABEL}\n\nedit this\n\n{line}"));
        assert_eq!(kept[1]["text"], format!("{NEW_LABEL}\n\n{line}"));
    }

    #[test]
    fn is_due_from_80_percent() {
        assert_eq!(due(None, Some(1000)), None, "nothing known");
        assert_eq!(due(Some(799), Some(1000)), None);
        assert_eq!(due(Some(800), Some(1000)), Some(80));
        assert_eq!(due(Some(1500), Some(1000)), Some(150));
        // Without a window, the default one.
        assert_eq!(due(Some(100_000), None), None);
        assert_eq!(due(Some(102_400), None), Some(80));
        assert_eq!(due(Some(u64::MAX), Some(1)), Some(u64::MAX), "no overflow");
    }

    #[test]
    fn clips_on_characters() {
        assert_eq!(clip("héllo", 10), "héllo");
        assert_eq!(clip("héllo", 2), "hé… [3 more characters]");
        assert_eq!(clip_middle("héllo", 5), "héllo");
        assert_eq!(
            clip_middle("héllo!", 4),
            "hé\n\n[… 2 characters left out …]\n\no!"
        );
    }

    #[test]
    fn keeps_the_first_message_and_the_unanswered_ones() {
        let text = |role, text: &str| message(role, json!([{ "type": "text", "text": text }]));
        let brief = text("user", "Step token: `abc`");
        let call = message(
            "assistant",
            json!([{ "type": "tool_use", "id": "t", "name": "x", "input": {} }]),
        );
        let results = message(
            "user",
            json!([{ "type": "tool_result", "tool_use_id": "t", "content": [] }]),
        );
        let kept = |kind: &str, label: &str, text: &str| json!({ "type": "text", "text": format!("{label}\n\n{text}"), KEPT: kind });
        let first_kept = kept(FIRST, FIRST_LABEL, "Step token: `abc`");

        // In the middle of the run the brief started: everything is summarised, the brief kept once.
        let messages = [brief.clone(), call.clone(), results.clone()];
        assert_eq!(keep(&messages, None), (3, vec![first_kept.clone()]));

        // Before a run: the new messages aren't summarised, but kept, after the brief.
        let watchdog = message(
            "user",
            json!([{ "type": "text", "text": "go on", "watchdog": "kanban" }]),
        );
        let messages = [
            brief.clone(),
            text("assistant", "done"),
            summary(),
            text("assistant", "more"),
            text("user", "third"),
            watchdog,
        ];
        let (split, got) = keep(&messages, None);
        assert_eq!(split, 4);
        assert_eq!(
            got,
            [
                first_kept.clone(),
                kept(NEW, NEW_LABEL, "third"),
                kept(NEW, NEW_LABEL, "go on"),
            ]
        );

        // Only new messages: nothing to summarise, and the first one is kept once.
        assert_eq!(keep(std::slice::from_ref(&brief), None).0, 0);
        assert_eq!(keep(std::slice::from_ref(&brief), None).1.len(), 1);
        // Nothing new after a summary.
        assert_eq!(keep(&[summary()], None), (1, vec![]));
    }

    #[test]
    fn keeps_the_request_a_run_works_on() {
        let text = |role, text: &str| message(role, json!([{ "type": "text", "text": text }]));
        let call = message(
            "assistant",
            json!([{ "type": "text", "text": "looking" }, { "type": "tool_use", "id": "t", "name": "x", "input": {} }]),
        );
        let results = message(
            "user",
            json!([{ "type": "tool_result", "tool_use_id": "t", "content": [] }]),
        );
        let kept = |kind: &str, label: &str, text: &str| json!({ "type": "text", "text": format!("{label}\n\n{text}"), KEPT: kind });
        let first = kept(FIRST, FIRST_LABEL, "hi");
        let request = kept(REQUEST, REQUEST_LABEL, "list it, detail-ZZZ");

        // Between rounds of tool calls: the run's request is summarised, and kept too.
        let mut messages = vec![
            text("user", "hi"),
            text("assistant", "hello"),
            text("user", "list it, detail-ZZZ"),
            call.clone(),
            results.clone(),
            call.clone(),
            results.clone(),
        ];
        let (split, got) = keep(&messages, None);
        assert_eq!(split, messages.len());
        assert_eq!(got, [first.clone(), request.clone()]);

        // Compacted again later in the same run: the request is kept once, from the last summary.
        let mut stored = summary();
        stored.content = Value::Array([stored.content.as_array().unwrap().clone(), got].concat());
        messages.push(stored.clone());
        messages.extend([call.clone(), results.clone()]);
        let got = keep(&messages, None).1;
        assert_eq!(got, [first.clone(), request.clone()]);
        messages.push(stored);
        messages.extend([call.clone(), results.clone()]);
        assert_eq!(keep(&messages, None).1, [first.clone(), request.clone()]);

        // Once the run answered, the next run doesn't keep it any more.
        messages.extend([text("assistant", "done"), text("user", "next")]);
        assert_eq!(
            keep(&messages, None).1,
            [first, kept(NEW, NEW_LABEL, "next")]
        );
    }

    #[test]
    fn keeps_long_messages_within_a_share_of_the_window() {
        let text = |role, text: String| message(role, json!([{ "type": "text", "text": text }]));
        let paste = "line of a log\n".repeat(2500); // 35,000 characters
        let messages = [
            text("user", "hi".into()),
            text("assistant", "hello".into()),
            text("user", paste.clone()),
        ];
        // The default window keeps 204,800 characters: the paste whole.
        let got = keep(&messages, None).1;
        assert_eq!(got[1]["text"], format!("{NEW_LABEL}\n\n{paste}"));
        // A small window: the short message whole, the long one cut to what's left.
        let got = keep(&messages, Some(5_000)).1;
        assert_eq!(got[0]["text"], format!("{FIRST_LABEL}\n\nhi"));
        let cut = got[1]["text"].as_str().unwrap();
        assert!(cut.contains("characters left out"), "{cut}");
        assert!(
            cut.chars().count() < 8_000 + NEW_LABEL.len() + 60,
            "{}",
            cut.len()
        );

        assert_eq!(shares(&[10, 100, 1000], 2000), [10, 100, 1000]);
        assert_eq!(shares(&[10, 1000, 1000], 610), [10, 300, 300]);
        assert_eq!(shares(&[], 10), Vec::<usize>::new());
    }
}
