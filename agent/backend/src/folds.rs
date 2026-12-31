//! Folded work: a finished part of a session, of which the model gets only the user's messages, the
//! final answer of each turn, and a note it wrote itself, without the reasoning, the tool calls and
//! their results. The messages stay as they are, for the page and for reading them back; what the model
//! gets is made from them each time (see [`view`] and `sessions::load_conversation`).
//!
//! `runs/fold.rs` decides what's folded and when. The model reads the whole of it with `work_read` (see
//! `read.rs`), and the user can unfold it on the page (see `page.rs`).

pub mod page;
pub mod read;

use serde::Serialize;
use serde_json::{Value, json};
use sqlx::{FromRow, SqliteConnection};

use crate::{
    attachments,
    error::ApiError,
    sessions::{APPROVALS_NOTE, Message},
};

/// The field that marks a text block as the note of folded work, with its number.
pub const MARKER: &str = "folded";
/// How many tokens are in how many characters: measured on what tools give, which is most of any work.
/// Code, logs and line numbers take far more tokens than prose of the same length.
const TOKENS: usize = 2;
const IN_CHARS: usize = 5;
/// About what an image takes, as characters: 1,500 tokens.
const IMAGE_CHARS: usize = 1_500 * IN_CHARS / TOKENS;

/// Starts the note, with its number for `{number}`.
const HEADER: &str = "[Note {number}, of folded work. The user's messages and your answers from it are \
above, word for word. Your reasoning, the tool calls and their results are gone from this conversation, \
and this note is what you wrote down of them. What it doesn't say, you don't know any more, not even a \
unit or a currency: look it up again rather than guess, where it was or with work_read (note {number}), \
and read a file again before you change it.]";

#[derive(Serialize, FromRow, Clone, Debug)]
pub struct Fold {
    pub number: i64,
    /// Its messages, from the first to the last.
    pub first_message: i64,
    pub last_message: i64,
    pub note: String,
    /// The package UIs made in it, a line each.
    #[serde(skip)]
    pub uis: String,
    /// About how many tokens it took, and takes now.
    pub tokens_before: i64,
    pub tokens_after: i64,
}

/// The folds in the conversation that the session's model has. A side job (see `runs/side_job.rs`) has
/// those that its parent had when it started.
pub async fn in_conversation(
    conn: &mut SqliteConnection,
    session: i64,
) -> Result<Vec<Fold>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT number, first_message, last_message, note, uis, tokens_before, tokens_after
         FROM folds JOIN sessions AS own ON own.id = ?
         WHERE unfolded_at IS NULL
           AND (session_id = own.id
                OR (session_id = own.parent_id AND folded_before <= own.branch_at))
         ORDER BY first_message",
    )
    .bind(session)
    .fetch_all(conn)
    .await?)
}

/// The messages as the model gets them: folded work as its requests, answers and note.
pub fn view(messages: Vec<Message>, folds: &[Fold]) -> Vec<Message> {
    let mut seen = Vec::with_capacity(messages.len());
    let mut messages = messages.into_iter().peekable();
    while let Some(message) = messages.next() {
        let within = |fold: &&Fold| (fold.first_message..=fold.last_message).contains(&message.id);
        let Some(fold) = folds.iter().find(within) else {
            seen.push(message);
            continue;
        };
        let mut work = vec![message];
        while let Some(message) = messages.next_if(|next| next.id <= fold.last_message) {
            work.push(message);
        }
        seen.extend(fold.view(&work));
    }
    seen
}

impl Fold {
    /// What the model gets of its messages.
    pub fn view(&self, work: &[Message]) -> Vec<Message> {
        let mut seen = Vec::new();
        let mut answer = None;
        for message in work {
            if message.role == "assistant" {
                answer = Some(message);
            } else if let Some(said) = said(message) {
                seen.extend(answer.take().and_then(said_in_text));
                seen.push(said);
            }
        }
        seen.extend(answer.and_then(said_in_text));
        if let Some(last) = work.last() {
            let note = json!([{ "type": "text", "text": self.text(), MARKER: self.number }]);
            seen.push(last.with("user", note));
        }
        seen
    }

    fn text(&self) -> String {
        let header = HEADER.replace("{number}", &self.number.to_string());
        let mut text = format!("{header}\n\n{}", self.note.trim());
        if !self.uis.is_empty() {
            text.push_str(&format!("\n\nThe package UIs made in it:\n{}", self.uis));
        }
        text
    }
}

fn blocks(message: &Message) -> &[Value] {
    message.content.as_array().map(Vec::as_slice).unwrap_or_default()
}

/// What someone wrote in a message, word for word, with the lines of the files attached to it.
fn said(message: &Message) -> Option<Message> {
    let said: Vec<Value> = blocks(message)
        .iter()
        .filter_map(|block| match attachments::line(block) {
            Some(line) => Some(json!({ "type": "text", "text": line })),
            None => (block["type"] == "text").then(|| block.clone()),
        })
        .collect();
    (!said.is_empty()).then(|| message.with("user", Value::Array(said)))
}

/// A reply's text, if it has some.
fn said_in_text(reply: &Message) -> Option<Message> {
    let has_text = |block: &&Value| {
        block["text"].as_str().is_some_and(|text| block["type"] == "text" && !text.trim().is_empty())
    };
    let text: Vec<Value> = blocks(reply).iter().filter(has_text).cloned().collect();
    (!text.is_empty()).then(|| reply.with("assistant", Value::Array(text)))
}

/// The words of someone's message, with the lines of its files, and without the agent's notes.
pub fn words(message: &Message) -> String {
    let said = said(message);
    let blocks = said.iter().flat_map(blocks).filter(|block| block.get(APPROVALS_NOTE).is_none());
    blocks.filter_map(|block| block["text"].as_str()).collect::<Vec<_>>().join("\n\n")
}

/// About how many tokens the messages take.
pub fn tokens(messages: &[Message]) -> usize {
    in_tokens(messages.iter().flat_map(blocks).map(size).sum())
}

/// About how many tokens of them are the work itself: reasoning, tool calls and their results.
pub fn work_tokens(messages: &[Message]) -> usize {
    let is_work = |block: &&Value| {
        matches!(block["type"].as_str(), Some("thinking" | "tool_use" | "tool_result"))
    };
    in_tokens(messages.iter().flat_map(blocks).filter(is_work).map(size).sum())
}

fn in_tokens(chars: usize) -> usize {
    chars * TOKENS / IN_CHARS
}

/// How long a block is, in characters.
fn size(block: &Value) -> usize {
    let chars = |key: &str| block[key].as_str().unwrap_or_default().chars().count();
    match block["type"].as_str() {
        Some("text") => chars("text"),
        Some("thinking") => chars("thinking"),
        Some("tool_use") => chars("name") + block["input"].to_string().chars().count(),
        Some("tool_result") => block["content"].as_array().into_iter().flatten().map(size).sum(),
        Some("image") => IMAGE_CHARS,
        Some("file") => {
            let image = if attachments::is_image(block) { IMAGE_CHARS } else { 0 };
            image + attachments::line(block).unwrap_or_default().chars().count()
        }
        _ => 0,
    }
}

#[cfg(test)]
mod tests;
