//! The agent's tool for asking the user questions in the chat: `ask_user`. The page shows them as a
//! form in place of the call. Nothing waits for the user: the call returns at once, and the run
//! ends after its reply's calls (see `runs.rs`), so the answers come as the user's next message,
//! whenever they write it. The questions stay in the stored call, and a session whose last message
//! holds that call's result waits for the user (see `sessions::asks_user`).
//!
//! The page sends the answers with the message (see [`Answers`]): its text block keeps them as
//! they were sent, for the page, and its text says them for the model (see [`render`]). A message
//! the user writes instead is their answer too. Subagents don't get the tool: nobody answers them.

use std::collections::HashSet;

use brxsys_tool_api::{ToolDefinition, ToolOutput};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// What the tool's name starts with, as a package's name would.
pub const NAME: &str = "ask";
/// The tool, as the model knows it.
pub const TOOL: &str = "ask_user";
/// How many questions a call asks at most, and how many options a question has at most.
const MAX_QUESTIONS: usize = 6;
const MAX_OPTIONS: usize = 10;
/// The call's result. The model reads it with the answers, in the user's next message.
const ASKED: &str = "The questions are shown to the user, and your turn ends here: their answers \
come as their next message.";

pub fn definitions() -> Vec<ToolDefinition> {
    vec![ToolDefinition {
        name: "user".into(),
        description: format!(
            "Ask the user questions in the chat, as a form they answer when they can: for a \
             decision or information only they have, especially a choice among options. Your turn \
             ends after this reply's calls, and the answers come as the user's next message, so \
             make it the reply's last call. At most {MAX_QUESTIONS} questions."
        ),
        input_schema: json!({
            "type": "object",
            "properties": {
                "questions": {
                    "type": "array",
                    "description": "The questions, in the order they're shown.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "id": {
                                "type": "string",
                                "description": "A short id, unique among the questions.",
                            },
                            "header": {
                                "type": "string",
                                "description": "A few words over the question, e.g. Database.",
                            },
                            "question": {
                                "type": "string",
                                "description": "The question, in Markdown.",
                            },
                            "kind": {
                                "type": "string",
                                "enum": ["single", "multiple", "text"],
                                "description": "single: one of the options (yes/no is two \
                                                options); multiple: any of them; text: a written \
                                                answer.",
                            },
                            "options": {
                                "type": "array",
                                "description": format!(
                                    "For single and multiple: 2 to {MAX_OPTIONS} options."
                                ),
                                "items": {
                                    "type": "object",
                                    "properties": {
                                        "label": { "type": "string" },
                                        "description": { "type": "string" },
                                    },
                                    "required": ["label"],
                                    "additionalProperties": false,
                                },
                            },
                            "recommended": {
                                "type": "array",
                                "items": { "type": "string" },
                                "description": "The labels of the options you recommend, if any.",
                            },
                            "why": {
                                "type": "string",
                                "description": "Why you recommend them, in a short sentence.",
                            },
                            "allow_other": {
                                "type": "boolean",
                                "description": "For single and multiple: the user may also write \
                                                an answer of their own.",
                            },
                        },
                        "required": ["id", "question", "kind"],
                        "additionalProperties": false,
                    },
                },
            },
            "required": ["questions"],
            "additionalProperties": false,
        }),
        requires_approval: false,
    }]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AskInput {
    questions: Vec<Question>,
}

/// A question, as the call asks it: what the answers are checked against. The rest of it (its
/// header, the options' descriptions, why options are recommended) is only for the page.
#[derive(Deserialize)]
struct Question {
    id: String,
    question: String,
    kind: Kind,
    #[serde(default)]
    options: Vec<Choice>,
    #[serde(default)]
    recommended: Vec<String>,
    #[serde(default)]
    allow_other: bool,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Single,
    Multiple,
    Text,
}

#[derive(Deserialize)]
struct Choice {
    label: String,
}

/// The user's answers to a call's questions, as the page sends them; the message keeps them in
/// its text block's `answers` field.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Answers {
    /// The `ask_user` call's id.
    pub call: String,
    /// A question left out wasn't answered.
    pub answers: Vec<Answer>,
}

/// The answer to one question: the options picked, and what the user wrote (a text question's
/// answer, or an answer of their own besides the options).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    /// The question's id.
    pub id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub selected: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// Runs the tool, by its name without the prefix: checks the questions, which the page shows
/// from the call's input.
pub fn call(name: &str, input: Value) -> ToolOutput {
    if name != "user" {
        return ToolOutput::error(format!("there's no tool called {name}"));
    }
    match questions(input) {
        Ok(_) => ToolOutput::text(ASKED),
        Err(err) => ToolOutput::error(err),
    }
}

/// The call's questions, checked: what the page can show, and the user can answer.
fn questions(input: Value) -> Result<Vec<Question>, String> {
    let input: AskInput =
        serde_json::from_value(input).map_err(|err| format!("invalid input: {err}"))?;
    let questions = input.questions;
    if questions.is_empty() || questions.len() > MAX_QUESTIONS {
        return Err(format!("ask 1 to {MAX_QUESTIONS} questions"));
    }
    let mut ids = HashSet::new();
    for question in &questions {
        let id = &question.id;
        if id.trim().is_empty() || !ids.insert(id) {
            return Err("each question needs an id of its own".into());
        }
        if question.question.trim().is_empty() {
            return Err(format!("question {id} has no text"));
        }
        let labels: Vec<&str> = question.options.iter().map(|o| o.label.as_str()).collect();
        let count = labels.len();
        match question.kind {
            Kind::Text if count > 0 => {
                return Err(format!("question {id} asks for text: it takes no options"));
            }
            Kind::Single | Kind::Multiple if !(2..=MAX_OPTIONS).contains(&count) => {
                return Err(format!("question {id} needs 2 to {MAX_OPTIONS} options"));
            }
            _ => {}
        }
        let unique: HashSet<&str> = labels.iter().copied().collect();
        if labels.iter().any(|label| label.trim().is_empty()) || unique.len() < count {
            return Err(format!("each option of question {id} needs a label of its own"));
        }
        if let Some(label) = question.recommended.iter().find(|label| !unique.contains(label.as_str())) {
            return Err(format!("question {id} recommends {label}, which isn't one of its options"));
        }
        if question.kind == Kind::Single && question.recommended.len() > 1 {
            return Err(format!("question {id} takes one answer: recommend one option at most"));
        }
    }
    Ok(questions)
}

/// The answers to the call's questions as the model reads them: each question, and what the user
/// picked or wrote. An error when they don't fit the questions.
pub fn render(input: Value, answers: &Answers) -> Result<String, String> {
    let questions =
        questions(input).map_err(|err| format!("the questions can't be answered: {err}"))?;
    let mut ids = HashSet::new();
    for answer in &answers.answers {
        let id = &answer.id;
        let Some(question) = questions.iter().find(|question| &question.id == id) else {
            return Err(format!("there's no question {id}"));
        };
        if !ids.insert(id) {
            return Err(format!("question {id} is answered twice"));
        }
        let options = &question.options;
        if let Some(label) = answer
            .selected
            .iter()
            .find(|label| !options.iter().any(|option| &option.label == *label))
        {
            return Err(format!("{label} isn't an option of question {id}"));
        }
        if question.kind != Kind::Multiple && answer.selected.len() > 1 {
            return Err(format!("question {id} takes one answer"));
        }
        let wrote = answer.text.as_deref().is_some_and(|text| !text.trim().is_empty());
        let single = question.kind == Kind::Single && !answer.selected.is_empty();
        if wrote && question.kind != Kind::Text && (!question.allow_other || single) {
            return Err(format!("question {id} takes one of its options"));
        }
    }
    let mut text = String::from("[The user's answers to your questions (ask_user):]");
    for question in &questions {
        let answer = answers.answers.iter().find(|answer| answer.id == question.id);
        let mut said: Vec<String> = answer.map(|answer| answer.selected.clone()).unwrap_or_default();
        let wrote = answer
            .and_then(|answer| answer.text.as_deref())
            .map(str::trim)
            .filter(|text| !text.is_empty());
        if let Some(wrote) = wrote {
            said.push(match question.kind {
                Kind::Text => wrote.to_owned(),
                _ => format!("Other: {wrote}"),
            });
        }
        let said = match said.is_empty() {
            true => "(no answer)".to_owned(),
            false => said.join("; "),
        };
        text.push_str(&format!("\n\nQ: {}\nA: {said}", question.question.trim()));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use brxsys_tool_api::Content;

    use super::*;

    fn asked() -> Value {
        json!({ "questions": [
            {
                "id": "db", "header": "Database", "question": "Which database?", "kind": "single",
                "options": [{ "label": "Postgres", "description": "Bigger" }, { "label": "SQLite" }],
                "recommended": ["SQLite"], "why": "It's one file.", "allow_other": true,
            },
            {
                "id": "extras", "question": "Which extras?", "kind": "multiple",
                "options": [{ "label": "Redis" }, { "label": "Search" }, { "label": "Mail" }],
            },
            { "id": "notes", "question": "Anything else?", "kind": "text" },
        ]})
    }

    fn text(output: &ToolOutput) -> &str {
        match &output.content[..] {
            [Content::Text { text }] => text,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn asks_and_says_the_turn_ends() {
        let output = call("user", asked());
        assert!(!output.is_error, "{output:?}");
        assert!(text(&output).contains("your turn ends here"));
        let tools = definitions();
        assert_eq!(tools[0].name, "user");
        assert!(tools[0].description.contains("At most 6 questions"));
    }

    #[test]
    fn says_what_is_wrong_with_the_questions() {
        let question = |fields: Value| {
            let mut question = json!({ "id": "q", "question": "Which?", "kind": "single" });
            question.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
            json!({ "questions": [question] })
        };
        let two = json!([{ "label": "a" }, { "label": "b" }]);
        for (input, error) in [
            (json!({ "questions": [] }), "ask 1 to 6 questions"),
            (json!({ "questions": [{ "id": "q" }] }), "invalid input"),
            (json!({}), "invalid input"),
            (question(json!({ "options": [{ "label": "a" }] })), "needs 2 to 10 options"),
            (question(json!({ "kind": "text", "options": two })), "takes no options"),
            (question(json!({ "kind": "maybe", "options": two })), "invalid input"),
            (question(json!({ "options": two, "id": " " })), "an id of its own"),
            (question(json!({ "options": two, "question": "" })), "has no text"),
            (question(json!({ "options": [{ "label": "a" }, { "label": "a" }] })), "a label of its own"),
            (question(json!({ "options": two, "recommended": ["c"] })), "recommends c"),
            (question(json!({ "options": two, "recommended": ["a", "b"] })), "recommend one option"),
            (json!({ "questions": [{ "id": "q", "question": "A?", "kind": "text" }], "approval": "?" }), "invalid input"),
        ] {
            let output = call("user", input.clone());
            assert!(output.is_error, "{input}");
            assert!(text(&output).contains(error), "{input}: {}", text(&output));
        }
        let twice = json!({ "questions": [
            { "id": "q", "question": "A?", "kind": "text" },
            { "id": "q", "question": "B?", "kind": "text" },
        ]});
        assert!(text(&call("user", twice)).contains("an id of its own"));
        // Multiple may recommend several.
        let output = call("user", question(json!({ "kind": "multiple", "options": two, "recommended": ["a", "b"] })));
        assert!(!output.is_error, "{output:?}");
    }

    #[test]
    fn renders_the_answers_for_the_model() {
        let answers = Answers {
            call: "c".into(),
            answers: vec![
                Answer { id: "db".into(), selected: vec![], text: Some(" MariaDB ".into()) },
                Answer {
                    id: "extras".into(),
                    selected: vec!["Redis".into(), "Mail".into()],
                    text: None,
                },
            ],
        };
        assert_eq!(
            render(asked(), &answers).unwrap(),
            "[The user's answers to your questions (ask_user):]\n\n\
             Q: Which database?\nA: Other: MariaDB\n\n\
             Q: Which extras?\nA: Redis; Mail\n\n\
             Q: Anything else?\nA: (no answer)"
        );
        let text = Answers {
            call: "c".into(),
            answers: vec![Answer { id: "notes".into(), selected: vec![], text: Some("No".into()) }],
        };
        assert!(render(asked(), &text).unwrap().ends_with("Q: Anything else?\nA: No"));
    }

    #[test]
    fn refuses_answers_that_dont_fit() {
        let answer = |id: &str, selected: &[&str], text: Option<&str>| Answers {
            call: "c".into(),
            answers: vec![Answer {
                id: id.into(),
                selected: selected.iter().map(|&label| label.into()).collect(),
                text: text.map(Into::into),
            }],
        };
        for (answers, error) in [
            (answer("nope", &[], None), "there's no question nope"),
            (answer("db", &["MySQL"], None), "MySQL isn't an option"),
            (answer("db", &["Postgres", "SQLite"], None), "takes one answer"),
            (answer("db", &["SQLite"], Some("MariaDB")), "takes one of its options"),
            (answer("extras", &[], Some("Kafka")), "takes one of its options"),
        ] {
            let err = render(asked(), &answers).unwrap_err();
            assert!(err.contains(error), "{err}");
        }
        let mut twice = answer("notes", &[], Some("a"));
        twice.answers.push(twice.answers[0].clone());
        assert!(render(asked(), &twice).unwrap_err().contains("answered twice"));
        let err = render(json!({}), &answer("db", &[], None)).unwrap_err();
        assert!(err.starts_with("the questions can't be answered"), "{err}");
    }

    /// Sessions whose runs ask, as the page and the packages see them.
    mod asking {
        use axum::http::StatusCode;

        use super::*;
        use crate::automations::tests::Agent;

        /// A session of user 1's whose run answers `text`; its id once the run is over.
        async fn session(agent: &Agent, text: &str) -> i64 {
            let start = json!({ "user": 1, "title": "t", "text": text, "model": "fake-1" });
            let (code, started) = agent
                .call("POST", "/automations/sessions", None, Some(start))
                .await;
            assert_eq!(code, StatusCode::CREATED, "{started}");
            let id = started["id"].as_i64().unwrap();
            agent.ended(id).await;
            id
        }

        /// Whether the page's list says the session waits for the user.
        async fn waiting(agent: &Agent, id: i64) -> bool {
            let (code, list) = agent.call("GET", "/sessions", Some(1), None).await;
            assert_eq!(code, StatusCode::OK, "{list}");
            let session = list.as_array().unwrap().iter().find(|s| s["id"] == id).unwrap();
            session["waiting"].as_bool().unwrap()
        }

        /// Sends a message from the page, with the session's model; its status code.
        async fn send(agent: &Agent, id: i64, mut body: Value) -> StatusCode {
            body["provider"] = json!("fake");
            body["model"] = json!("fake-1");
            let path = format!("/sessions/{id}/messages");
            let (code, _) = agent.call("POST", &path, Some(1), Some(body)).await;
            if code == StatusCode::OK {
                agent.ended(id).await;
            }
            code
        }

        /// The reply's questions end the turn, the reply's other calls run, and the session waits
        /// for the answers, for the page and for packages, until they come.
        #[tokio::test]
        async fn asking_ends_the_turn_until_the_answers_come() {
            let agent = Agent::new().await;
            let id = session(&agent, "ask").await;
            let status = agent.status(id).await;
            assert_eq!(status["last_end"], "end_turn");
            assert_eq!(status["waiting"], true);
            assert!(waiting(&agent, id).await);

            // The model wasn't asked again with the results.
            let messages = agent.messages(id).await;
            assert_eq!(messages.len(), 3, "{messages:?}");
            let calls = &messages[1]["content"];
            assert_eq!(calls[0]["name"], "ask_user");
            let results = &messages[2]["content"];
            let asked = results[0]["content"][0]["text"].as_str().unwrap();
            assert!(asked.contains("your turn ends here"), "{asked}");
            assert_eq!(results[1]["tool_use_id"], calls[1]["id"]);
            let listed = results[1]["content"][0]["text"].as_str().unwrap();
            assert!(!listed.contains("didn't run"), "{listed}");

            // Answers that don't fit are refused, and the session still waits.
            let call = calls[0]["id"].clone();
            let answers = |answers: Value| json!({ "answers": { "call": call, "answers": answers } });
            let wrong = json!({ "answers": { "call": "other", "answers": [] } });
            assert_eq!(send(&agent, id, wrong).await, StatusCode::CONFLICT);
            let unknown = answers(json!([{ "id": "nope", "selected": ["x"] }]));
            assert_eq!(send(&agent, id, unknown).await, StatusCode::BAD_REQUEST);
            let mut with_text = answers(json!([]));
            with_text["text"] = json!("and this");
            assert_eq!(send(&agent, id, with_text).await, StatusCode::BAD_REQUEST);
            assert!(waiting(&agent, id).await);

            let given = json!([
                { "id": "db", "selected": ["SQLite"] },
                { "id": "notes", "text": "Keep it small" },
            ]);
            assert_eq!(send(&agent, id, answers(given.clone())).await, StatusCode::OK);
            let messages = agent.messages(id).await;
            let block = &messages[3]["content"][0];
            assert_eq!(block["answers"], json!({ "call": call, "answers": given }));
            assert_eq!(
                block["text"],
                "[The user's answers to your questions (ask_user):]\n\n\
                 Q: Which database?\nA: SQLite\n\n\
                 Q: Anything else?\nA: Keep it small"
            );
            // The run answered them.
            assert_eq!(messages[4]["content"][0]["text"], "done");
            assert!(!waiting(&agent, id).await);
            assert_eq!(agent.status(id).await["waiting"], false);
            // Once.
            let again = answers(json!([{ "id": "db", "selected": ["SQLite"] }]));
            assert_eq!(send(&agent, id, again).await, StatusCode::CONFLICT);
        }

        /// A message the user writes instead answers the questions too; questions the tool refused
        /// end nothing.
        #[tokio::test]
        async fn a_message_answers_too_and_bad_questions_end_nothing() {
            let agent = Agent::new().await;
            let id = session(&agent, "ask").await;
            assert!(waiting(&agent, id).await);
            assert_eq!(send(&agent, id, json!({ "text": "end" })).await, StatusCode::OK);
            assert!(!waiting(&agent, id).await);

            let id = session(&agent, "ask badly").await;
            let messages = agent.messages(id).await;
            assert_eq!(messages[2]["content"][0]["is_error"], true);
            assert_eq!(messages.last().unwrap()["content"][0]["text"], "went on");
            assert!(!waiting(&agent, id).await);
            assert_eq!(agent.status(id).await["waiting"], false);
        }
    }
}
