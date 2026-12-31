//! The shape of the answer that the agent asks for, as a JSON Schema. The page checks answers against
//! it (`misfit.js`), which knows only a part of JSON Schema: what it doesn't know is refused here, so
//! that no rule is silently left out. So is asking for a secret: an answer goes to the model and is
//! kept with the conversation.

use serde_json::{Map, Value};

/// The biggest a schema may be, in bytes as JSON.
const MAX_BYTES: usize = 5_000;
const TYPES: [&str; 7] = ["string", "number", "integer", "boolean", "array", "object", "null"];
/// The rules `misfit.js` knows whose value is a number.
const LIMITS: [&str; 6] = ["minimum", "maximum", "minLength", "maxLength", "minItems", "maxItems"];
/// What only says something about a value.
const NOTES: [&str; 6] = ["title", "description", "default", "examples", "format", "$schema"];

/// Whether `schema` can be asked for. The error is for the model that wrote it.
pub fn check(schema: &Value) -> Result<(), String> {
    let fields = schema["properties"].as_object();
    if schema["type"] != "object" || fields.is_none_or(Map::is_empty) {
        return Err("`output` must be the JSON Schema of the answer, with \"type\": \"object\" and \
                    its `properties`"
            .into());
    }
    let bytes = schema.to_string().len();
    if bytes > MAX_BYTES {
        return Err(format!(
            "`output` is {bytes} bytes as JSON, and at most {MAX_BYTES} are allowed: ask for less, or \
             for ids instead of a list of all the choices"
        ));
    }
    check_value("output", schema)
}

/// Checks the schema of one value, which is at `at` for the model.
fn check_value(at: &str, schema: &Value) -> Result<(), String> {
    let Some(rules) = schema.as_object() else {
        return Err(format!("`{at}` must be a JSON Schema, an object"));
    };
    let types: Vec<&str> = match &schema["type"] {
        Value::String(one) => vec![one],
        Value::Array(several) => several.iter().map(|one| one.as_str().unwrap_or_default()).collect(),
        _ => Vec::new(),
    };
    if types.is_empty() || !types.iter().all(|one| TYPES.contains(one)) {
        return Err(format!("`{at}` needs a `type`, one or more of {}", TYPES.join(", ")));
    }
    for (rule, value) in rules {
        let right = match rule.as_str() {
            "type" => true,
            "enum" => value.as_array().is_some_and(|choices| !choices.is_empty()),
            "required" => value.as_array().is_some_and(|names| names.iter().all(Value::is_string)),
            "uniqueItems" => value.is_boolean(),
            "properties" => value.is_object(),
            "additionalProperties" => value.is_boolean() || value.is_object(),
            "items" => value.is_object(),
            limit if LIMITS.contains(&limit) => value.is_number(),
            note if NOTES.contains(&note) => true,
            _ => {
                return Err(format!(
                    "`{at}` has `{rule}`, which isn't supported: use only type, enum, properties, \
                     required, additionalProperties, items, uniqueItems, {}, and say the rest in the \
                     `description` of the UI",
                    LIMITS.join(", ")
                ));
            }
        };
        if !right {
            return Err(format!("`{at}` has a wrong `{rule}`"));
        }
    }
    let known = schema["properties"].as_object();
    for name in schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        if !known.is_some_and(|known| known.contains_key(name)) {
            return Err(format!("`{at}` requires `{name}`, which isn't in its `properties`"));
        }
    }
    for (name, value) in known.into_iter().flatten() {
        check_value(&format!("{at}.{name}"), value)?;
        if takes_text(value) && names_secret(name, value) {
            return Err(format!(
                "`{at}.{name}` asks for a secret, and answers are kept with the conversation: ask for it \
                 with the UI `request` of the package `vault` instead (vault/request, in its skill \
                 vault/secrets). If it isn't one, name it for what it is, e.g. `secret_name`"
            ));
        }
    }
    if schema["additionalProperties"].is_object() {
        check_value(&format!("{at}.*"), &schema["additionalProperties"])?;
    }
    if !schema["items"].is_null() {
        check_value(&format!("{at}[]"), &schema["items"])?;
    }
    Ok(())
}

/// Whether the user can write what they want in a value of `schema`, or in the items of its list.
fn takes_text(schema: &Value) -> bool {
    let is = |kind: &str| {
        let types = &schema["type"];
        types == kind || types.as_array().is_some_and(|types| types.iter().any(|one| one == kind))
    };
    let items = &schema["items"];
    (is("string") && schema["enum"].is_null()) || (is("array") && !items.is_null() && takes_text(items))
}

/// Whether a value is a secret by its name or what's said about it.
fn names_secret(name: &str, schema: &Value) -> bool {
    let name = words(name);
    if is_secret(&name) || name.last().is_some_and(|last| last == "token") {
        return true;
    }
    ["title", "description"]
        .iter()
        .any(|note| is_secret(&words(schema[note].as_str().unwrap_or_default())))
}

/// Whether one of the words is a secret and not something about one, such as the name of a secret.
fn is_secret(words: &[String]) -> bool {
    const ABOUT: [&str; 12] = [
        "name", "names", "id", "ids", "policy", "length", "rule", "rules", "manager", "hint", "type", "label",
    ];
    const ALONE: [&str; 11] = [
        "password", "passwords", "passwd", "pwd", "passphrase", "passcode", "secret", "secrets", "credential",
        "credentials", "otp",
    ];
    const KINDS: [(&str, &[&str]); 3] = [
        ("key", &["api", "private", "access", "ssh", "signing", "encryption", "license"]),
        ("token", &["api", "access", "auth", "bearer", "login", "refresh", "session", "bot"]),
        ("code", &["recovery", "backup", "verification", "2fa", "pin"]),
    ];
    (0..words.len()).any(|at| {
        let word = words[at].as_str();
        let secret = ALONE.contains(&word)
            || at > 0
                && KINDS.iter().any(|(kind, before)| {
                    word.strip_suffix('s').unwrap_or(word) == *kind && before.contains(&words[at - 1].as_str())
                });
        secret && !words.get(at + 1).is_some_and(|next| ABOUT.contains(&next.as_str()))
    })
}

/// The words in a name or a text, in lower case: `apiKey` and `api_key` are both `api key`.
fn words(text: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut before = ' ';
    for letter in text.chars() {
        let starts = letter.is_uppercase() && before.is_lowercase();
        if starts || !letter.is_alphanumeric() {
            words.push(String::new());
        }
        if letter.is_alphanumeric() {
            words.last_mut().expect("there's always one").extend(letter.to_lowercase());
        }
        before = letter;
    }
    words.retain(|word| !word.is_empty());
    words
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn with(name: &str, value: Value) -> Value {
        json!({ "type": "object", "properties": { name: value } })
    }

    #[test]
    fn takes_what_the_page_can_check() {
        let schema = json!({
            "type": "object",
            "description": "What goes into the release",
            "properties": {
                "task_ids": { "type": "array", "items": { "type": "integer" }, "minItems": 1, "uniqueItems": true },
                "when": { "type": "string", "enum": ["now", "later"], "title": "When" },
                "note": { "type": ["string", "null"], "maxLength": 200 },
                "points": { "type": "object", "additionalProperties": { "type": "number", "minimum": 0 } },
                "required": { "type": "boolean" },
            },
            "required": ["task_ids", "when"],
            "additionalProperties": false,
        });
        assert_eq!(check(&schema), Ok(()));
    }

    #[test]
    fn says_what_is_wrong_and_where() {
        let object = "must be the JSON Schema of the answer";
        for (schema, said) in [
            (Value::Null, object),
            (json!({ "type": "array", "items": { "type": "string" } }), object),
            (json!({ "type": "object", "properties": {} }), object),
            (with("a", json!({})), "`output.a` needs a `type`"),
            (with("a", json!(true)), "`output.a` must be a JSON Schema"),
            (with("a", json!({ "type": "text" })), "`output.a` needs a `type`"),
            (with("a", json!({ "type": "string", "pattern": "x" })), "`output.a` has `pattern`"),
            (with("a", json!({ "type": "string", "enum": [] })), "`output.a` has a wrong `enum`"),
            (with("a", json!({ "type": "array", "items": { "type": "number", "minimum": "1" } })), "`output.a[]` has a wrong `minimum`"),
            (with("a", json!({ "type": "object", "additionalProperties": { "oneOf": [] } })), "`output.a.*` needs"),
            (json!({ "type": "object", "properties": { "a": { "type": "null" } }, "required": ["b"] }), "requires `b`"),
            (with("a", json!({ "type": "string", "description": "x".repeat(MAX_BYTES) })), "at most 5000"),
        ] {
            let error = check(&schema).unwrap_err();
            assert!(error.contains(said), "{schema}: {error}");
        }
    }

    #[test]
    fn refuses_to_ask_for_a_secret() {
        let text = json!({ "type": "string" });
        let said = |note: &str| json!({ "type": "string", "description": note });
        let list = json!({ "type": "array", "items": { "type": "string" } });
        for (name, value) in [
            ("password", text.clone()),
            ("apiKey", text.clone()),
            ("db_password", json!({ "type": ["string", "null"] })),
            ("github_token", text.clone()),
            ("recovery-codes", list.clone()),
            ("value", said("The API key of the mail server")),
        ] {
            let schema = with("login", with(name, value));
            let error = check(&schema).unwrap_err();
            assert!(error.contains("vault/request"), "{name}: {error}");
        }
        for (name, value) in [
            ("max_tokens", text.clone()),
            ("secret_name", text.clone()),
            ("secret_ids", list),
            ("rotate_password", json!({ "type": "boolean" })),
            ("secret", json!({ "type": "string", "enum": ["mail", "backup"] })),
            ("key", said("Which key opens the search")),
            ("note", said("Anything else")),
        ] {
            assert_eq!(check(&with(name, value)), Ok(()), "{name}");
        }
    }
}
