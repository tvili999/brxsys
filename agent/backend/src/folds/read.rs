//! `work_read`: the agent's tool for reading folded work back, whole, in pages or by a search.

use brxsys_tool_api::{ToolDefinition, ToolOutput};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::SqlitePool;

use super::blocks;
use crate::{
    attachments,
    error::ApiError,
    images,
    sessions::{self, Message},
};

/// What the tools' names start with, as a package's name would.
pub const NAME: &str = "work";
/// How long a page is, in bytes.
const PAGE_BYTES: usize = 20_000;
/// How many lines a search gives, and how long each may be, in characters.
const MAX_FOUND: usize = 60;
const MAX_LINE_CHARS: usize = 400;

pub fn definitions() -> Vec<ToolDefinition> {
    vec![ToolDefinition {
        name: "read".into(),
        description: "Read folded work of this session back, by the number of its note: the \
                      messages with your reasoning, the tool calls and their whole results, as \
                      text. It comes in pages. With search, only the lines that have those words \
                      come, each with its page. For what may have changed since, such as a file, \
                      look at the source instead."
            .into(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "note": { "type": "integer", "description": "The note's number." },
                "page": { "type": "integer", "description": "Which page, from 1, the default." },
                "search": {
                    "type": "string",
                    "description": "Gives the lines with this text instead, in any case.",
                },
            },
            "required": ["note"],
            "additionalProperties": false,
        }),
        requires_approval: false,
    }]
}

#[derive(Deserialize)]
struct ReadInput {
    note: i64,
    #[serde(default)]
    page: Option<usize>,
    #[serde(default)]
    search: Option<String>,
}

pub async fn call(db: &SqlitePool, session: i64, name: &str, input: Value) -> ToolOutput {
    if name != "read" {
        return ToolOutput::error(format!("there's no tool called {name}"));
    }
    let input: ReadInput = match serde_json::from_value(input) {
        Ok(input) => input,
        Err(err) => return ToolOutput::error(format!("invalid input: {err}")),
    };
    let messages = match folded(db, session, input.note).await {
        Ok(Some(messages)) => messages,
        Ok(None) => {
            return ToolOutput::error(format!("this session has no folded work {}", input.note));
        }
        Err(err) => return ToolOutput::error(format!("couldn't read it: {err:?}")),
    };
    let text = render(&messages);
    let pages = pages(&text);
    match input.search.as_deref().map(str::trim).filter(|search| !search.is_empty()) {
        Some(search) => ToolOutput::text(find(&pages, search)),
        None => match pages.get(input.page.unwrap_or(1).wrapping_sub(1)) {
            Some(page) => ToolOutput::text(format!(
                "[Folded work {}, page {} of {}]\n\n{page}",
                input.note,
                input.page.unwrap_or(1),
                pages.len(),
            )),
            None => ToolOutput::error(format!("it has the pages 1 to {}", pages.len())),
        },
    }
}

/// The messages of the session's folded work with this number, or for a side job of its parent's, also
/// when it was unfolded since.
async fn folded(
    db: &SqlitePool,
    session: i64,
    number: i64,
) -> Result<Option<Vec<Message>>, ApiError> {
    let fold: Option<(i64, i64, i64)> = sqlx::query_as(
        "SELECT session_id, first_message, last_message
         FROM folds JOIN sessions AS own ON own.id = ?
         WHERE number = ? AND (session_id = own.id
                OR (session_id = own.parent_id AND folded_before <= own.branch_at))",
    )
    .bind(session)
    .bind(number)
    .fetch_optional(db)
    .await?;
    match fold {
        Some((session, first, last)) => {
            Ok(Some(sessions::messages_between(db, session, first, last).await?))
        }
        None => Ok(None),
    }
}

/// The messages as text, whole.
fn render(messages: &[Message]) -> String {
    let mut out = String::new();
    for message in messages {
        let who = if message.role == "assistant" { "You" } else { "The user" };
        for block in blocks(message) {
            let text = |key: &str| block[key].as_str().unwrap_or_default();
            let part = match block["type"].as_str() {
                Some("text") => format!("{who}: {}", text("text")),
                Some("thinking") => format!("You thought: {}", text("thinking")),
                Some("tool_use") => format!("You called {}: {}", text("name"), block["input"]),
                Some("file") => format!("{who}: {}", attachments::line(block).unwrap_or_default()),
                Some("tool_result") => {
                    let content = block["content"].as_array().into_iter().flatten();
                    let content: Vec<_> = content
                        .filter_map(|part| match part["text"].as_str() {
                            Some(text) => Some(text.to_owned()),
                            None => images::placeholder(part),
                        })
                        .collect();
                    let label = if block["is_error"] == true { "It failed" } else { "It gave" };
                    format!("{label}: {}", content.join("\n"))
                }
                _ => continue,
            };
            out.push_str(&part);
            out.push_str("\n\n");
        }
    }
    out
}

/// The text in pages, each ending with a line where there's one to end with.
fn pages(text: &str) -> Vec<&str> {
    let mut pages = Vec::new();
    let mut rest = text.trim_end();
    while rest.len() > PAGE_BYTES {
        let end = rest.floor_char_boundary(PAGE_BYTES);
        let end = rest[..end].rfind('\n').map_or(end, |line| line + 1);
        let (page, more) = rest.split_at(end);
        pages.push(page);
        rest = more;
    }
    pages.push(rest);
    pages
}

/// The lines with the text, each with its page.
fn find(pages: &[&str], search: &str) -> String {
    let wanted = search.to_lowercase();
    let lines = pages.iter().enumerate().flat_map(|(at, page)| {
        page.lines().map(move |line| (at + 1, line))
    });
    let mut found = lines.filter(|(_, line)| line.to_lowercase().contains(&wanted));
    let shown: Vec<String> = found
        .by_ref()
        .take(MAX_FOUND)
        .map(|(page, line)| format!("page {page}: {}", around(line, &wanted)))
        .collect();
    match (shown.len(), found.count()) {
        (0, _) => format!("nothing in it has {search:?}; it has {} pages", pages.len()),
        (_, 0) => shown.join("\n"),
        (_, more) => format!("{}\n[{more} more lines]", shown.join("\n")),
    }
}

/// The line, or for a long one what's around the text it was found by.
fn around(line: &str, wanted: &str) -> String {
    let count = line.chars().count();
    if count <= MAX_LINE_CHARS {
        return line.to_owned();
    }
    let lower = line.to_lowercase();
    let at = lower.find(wanted).map_or(0, |at| lower[..at].chars().count());
    let start = at.saturating_sub(MAX_LINE_CHARS / 4).min(count - MAX_LINE_CHARS);
    let part: String = line.chars().skip(start).take(MAX_LINE_CHARS).collect();
    format!("…{part}…")
}
