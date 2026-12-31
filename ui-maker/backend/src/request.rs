//! What the agent asks for: a description and the data the UI shows, and what a model is told of
//! them.

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::{level::Level, shape};

/// The longest a description may be, in characters.
pub const MAX_DESCRIPTION_CHARS: usize = 4_000;
/// The biggest the data may be, in bytes as JSON. The agent has a limit for all the parameters too,
/// which this and an ordinary description fit in.
pub const MAX_INPUT_BYTES: usize = 15_000;
/// How much of the data the model sees, in characters: enough to know what the values are like.
const SAMPLE_CHARS: usize = 4_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub description: String,
    pub input: Value,
    pub level: Level,
}

impl Request {
    /// Reads a UI's parameters. The error is for the model that wrote them, so it says what to do.
    pub fn read(params: &Value) -> Result<Self, String> {
        let description = params["description"].as_str().unwrap_or_default().trim();
        if description.is_empty() {
            return Err("`description` is empty: say what the UI is for and what's on it".into());
        }
        let chars = description.chars().count();
        if chars > MAX_DESCRIPTION_CHARS {
            return Err(format!(
                "`description` has {chars} characters, and at most {MAX_DESCRIPTION_CHARS} are \
                 allowed: say what matters, and leave the data to `input`"
            ));
        }
        let input = &params["input"];
        if !input.is_object() {
            return Err("`input` must be an object with the data the UI shows".into());
        }
        let bytes = input.to_string().len();
        if bytes > MAX_INPUT_BYTES {
            return Err(format!(
                "`input` is {bytes} bytes as JSON, and at most {MAX_INPUT_BYTES} are allowed: leave \
                 out what the UI doesn't show, shorten or round the values, or sum up the rows"
            ));
        }
        let level = match &params["level"] {
            Value::Null => Level::default(),
            level => level.as_str().and_then(Level::parse).ok_or(
                "`level` must be \"fast\", as when it's left out, or \"capable\" for a complex UI",
            )?,
        };
        Ok(Self {
            description: description.to_owned(),
            input: input.clone(),
            level,
        })
    }

    /// The same for requests that the same UI answers: those with the same description and level,
    /// and data of the same shape. The model isn't in it, so a UI is still used after the model changes.
    pub fn key(&self) -> String {
        let mut what: Vec<Value> = vec![
            "show".into(),
            self.description.as_str().into(),
            shape::of(&self.input),
        ];
        // Left out for the fast one, so the UIs from before there were levels are still used.
        if self.level != Level::Fast {
            what.push(self.level.as_str().into());
        }
        Sha256::digest(Value::from(what).to_string())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    /// The message that asks a model for the UI.
    pub fn message(&self) -> String {
        let pretty = |value: &Value| serde_json::to_string_pretty(value).unwrap_or_default();
        let data = pretty(&self.input);
        let sample = match data.char_indices().nth(SAMPLE_CHARS) {
            Some((end, _)) => format!("{}\n… (cut)", &data[..end]),
            None => data,
        };
        format!(
            "What it's for:\n{}\n\nShape of `ui.input` (\"key?\" is optional):\n{}\n\n\
             A sample of it, only to see what the values are like:\n{sample}",
            self.description,
            pretty(&shape::of(&self.input)),
        )
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn request(description: &str, input: Value) -> Request {
        Request::read(&json!({ "description": description, "input": input })).unwrap()
    }

    #[test]
    fn says_what_to_do_about_wrong_parameters() {
        let long = "é".repeat(MAX_DESCRIPTION_CHARS);
        assert_eq!(request(&format!(" {long}\n"), json!({})).description, long);
        for (params, said) in [
            (json!({ "description": " ", "input": {} }), "`description` is empty"),
            (json!({ "description": format!("{long}!"), "input": {} }), "has 4001 characters, and at most 4000"),
            (json!({ "description": "x" }), "`input` must be an object"),
            (json!({ "description": "x", "input": [1] }), "`input` must be an object"),
            (json!({ "description": "x", "input": { "a": "x".repeat(MAX_INPUT_BYTES) } }), "sum up the rows"),
            (json!({ "description": "x", "input": {}, "level": "opus" }), "`level` must be \"fast\""),
            (json!({ "description": "x", "input": {}, "level": 1 }), "`level` must be \"fast\""),
        ] {
            let error = Request::read(&params).unwrap_err();
            assert!(error.contains(said), "{error}");
        }
    }

    #[test]
    fn the_key_is_of_the_description_the_shape_and_the_level() {
        let key = request("A chart", json!({ "days": [1, 2] })).key();
        assert_eq!(key, request(" A chart ", json!({ "days": [3] })).key());
        assert_ne!(key, request("A table", json!({ "days": [1, 2] })).key());
        assert_ne!(key, request("A chart", json!({ "days": ["1"] })).key());
        let of_level = |level: Value| {
            let params = json!({ "description": "A chart", "input": { "days": [1] }, "level": level });
            Request::read(&params).unwrap().key()
        };
        assert_eq!(key, of_level(json!("fast")));
        assert_eq!(key, of_level(Value::Null));
        assert_ne!(key, of_level(json!("capable")));
        let before_levels = "7784c30aaa06ea7155cc2dc0bc504534fae0b7037069fbbbbb03d44952e0a52e";
        assert_eq!(key, before_levels, "the UIs in the database are still found");
    }

    #[test]
    fn the_message_has_the_start_of_the_data() {
        let message = request("A chart", json!({ "days": ["é".repeat(5_000)] })).message();
        assert!(message.starts_with("What it's for:\nA chart\n\nShape of"), "{message}");
        assert!(message.contains("\"days\": [\n    \"string\"\n  ]"), "{message}");
        assert!(message.ends_with("é\n… (cut)"));
        assert!(message.chars().count() < 4_300);
    }
}
