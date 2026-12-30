//! The UI `request` for the agent's chat (the UI part of `brxsys-tool-api`): a form in the agent's
//! reply, where the user enters the credentials it asks for. The values go straight to the vault;
//! the agent only hears where they are. The page is in the frontend's `src/request/`.
//!
//! - `POST /ai/v1/ui/request/check`: what the parameters' schema can't say.
//! - `POST /api/request`: saves what the user entered, as the user, and returns the answer the page
//!   gives to the agent. It's made here, so that it has no value in it, also not a text field's.

use std::collections::{HashMap, HashSet};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State, rejection::JsonRejection},
    http::StatusCode,
    routing::post,
};
use brxsys_tool_api::{Display, UiCheck, UiDefinition};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{
    AppState,
    entries::{
        FieldInput, FileInput, MAX_BODY, MAX_NAME, NAME_PATTERN, bad, check_content, check_name,
        store,
    },
    error::{ApiError, SecretJson},
    patch::Patch,
    store::{Draft, Kind},
    temporary::{PREFIX, short_name},
    temporary_api::save_temporary,
    user::{Caller, User},
};

const MAX_FIELDS: usize = 10;
const MAX_OPTIONS: usize = 50;
/// The most the texts may be, in characters.
const MAX_TITLE: usize = 200;
const MAX_REASON: usize = 1000;
const MAX_LABEL: usize = 100;
const MAX_HELP: usize = 500;
const MAX_OPTION: usize = 200;

/// The path the agent calls.
pub fn router() -> Router<AppState> {
    Router::new().route("/ai/v1/ui/request/check", post(check))
}

/// The page's own, under `/api`.
pub fn api_router() -> Router<AppState> {
    Router::new()
        .route("/request", post(save))
        .layer(DefaultBodyLimit::max(MAX_BODY))
}

pub fn definition() -> UiDefinition {
    let text = |max: usize, description: &str| json!({ "type": "string", "minLength": 1, "maxLength": max, "description": description });
    let name = |description: &str| json!({ "type": "string", "pattern": NAME_PATTERN, "maxLength": MAX_NAME, "description": description });
    UiDefinition {
        name: "request".into(),
        description: "Asks the user for credentials with a form, as a block. What they enter goes \
                      straight to the vault, not to you: the answer says whether they saved or \
                      declined, and the name of the entry to read it from. It's kept for 24 \
                      hours, unless they save it permanently under a name."
            .into(),
        params: json!({
            "type": "object",
            "properties": {
                "title": text(MAX_TITLE, "What is asked for, e.g. `Login for the staging \
                    server`. It becomes the entry's description too. Plain text."),
                "reason": text(MAX_REASON, "Why you need it. Plain text."),
                "fields": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": MAX_FIELDS,
                    "items": {
                        "type": "object",
                        "properties": {
                            "name": name("The field's name in the entry: lowercase letters, \
                                digits and single hyphens, e.g. `password`."),
                            "type": {
                                "enum": ["text", "secret", "long_text", "file", "choice", "totp"],
                                "description": "text: shown as it's typed, e.g. a user name. \
                                    secret: hidden, on one line. long_text: a secret of several \
                                    lines, e.g. an SSH key. file: an upload of at most 1 MB. \
                                    choice: one of `options`. totp: the setup key of a \
                                    second factor, or its otpauth:// link; you read the current \
                                    one-time code from the entry, never the key.",
                            },
                            "label": text(MAX_LABEL, "What the user sees instead of the name."),
                            "help": text(MAX_HELP, "A line under the field, e.g. where to find \
                                it. Plain text."),
                            "required": {
                                "type": "boolean",
                                "description": "Whether it must be filled in; true by default.",
                            },
                            "default": text(MAX_OPTION, "What's filled in at first, only for \
                                text and choice. Never a secret."),
                            "options": {
                                "type": "array",
                                "minItems": 1,
                                "maxItems": MAX_OPTIONS,
                                "items": { "type": "string", "minLength": 1, "maxLength": MAX_OPTION },
                                "description": "What can be chosen, only for choice.",
                            },
                        },
                        "required": ["name", "type"],
                        "additionalProperties": false,
                    },
                },
                "name": name("A name to suggest for when they save it permanently, e.g. `gitlab-bot`."),
                "keep": {
                    "enum": ["temporary", "permanent"],
                    "description": "What to suggest, temporary by default: an entry that deletes \
                        itself after 24 hours, or one that stays, under a name. It only says \
                        which button stands out; the user can take the other.",
                },
            },
            "required": ["title", "fields"],
            "additionalProperties": false,
        }),
        // Not in a folder: the build's page finds its files relative to its own address.
        path: "/request".into(),
        display: vec![Display::Block],
        answers: true,
    }
}

/// The UI's parameters.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    title: String,
    #[serde(default)]
    reason: Option<String>,
    fields: Vec<Asked>,
    #[serde(default)]
    name: Option<String>,
    /// Only for the page.
    #[serde(default, rename = "keep")]
    _keep: Option<Keep>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Keep {
    Temporary,
    Permanent,
}

/// A field the agent asks for.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    name: String,
    #[serde(rename = "type")]
    kind: AskedKind,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    help: Option<String>,
    #[serde(default = "yes")]
    required: bool,
    #[serde(default)]
    default: Option<String>,
    #[serde(default)]
    options: Option<Vec<String>>,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum AskedKind {
    Text,
    Secret,
    LongText,
    File,
    Choice,
    Totp,
}

impl AskedKind {
    /// What it's stored as.
    fn stored(self) -> Kind {
        match self {
            Self::Text | Self::Choice => Kind::Text,
            Self::Secret | Self::LongText => Kind::Secret,
            Self::File => Kind::File,
            Self::Totp => Kind::Totp,
        }
    }
}

fn check_text(text: &str, max: usize, what: &str) -> Result<(), ApiError> {
    if text.trim().is_empty() || text.chars().count() > max {
        return Err(bad(format!("{what} must be 1 to {max} characters long")));
    }
    Ok(())
}

impl Params {
    /// Everything about them, also what the schema says, which only the agent checks.
    fn check(&self) -> Result<(), ApiError> {
        check_text(&self.title, MAX_TITLE, "the title")?;
        if let Some(reason) = &self.reason {
            check_text(reason, MAX_REASON, "the reason")?;
        }
        if let Some(name) = &self.name {
            check_name(name, "the suggested name")?;
            if name.starts_with(PREFIX) {
                return Err(bad(format!(
                    "the suggested name can't start with {PREFIX}: that's for temporary entries"
                )));
            }
        }
        if self.fields.is_empty() || self.fields.len() > MAX_FIELDS {
            return Err(bad(format!("ask for 1 to {MAX_FIELDS} fields")));
        }
        let mut names = HashSet::new();
        for field in &self.fields {
            check_name(&field.name, "a field's name")?;
            if !names.insert(&field.name) {
                return Err(bad(format!("there are two fields named {}", field.name)));
            }
            field.check()?;
        }
        Ok(())
    }
}

impl Asked {
    fn check(&self) -> Result<(), ApiError> {
        let name = &self.name;
        if let Some(label) = &self.label {
            check_text(label, MAX_LABEL, &format!("{name}'s label"))?;
        }
        if let Some(help) = &self.help {
            check_text(help, MAX_HELP, &format!("{name}'s help"))?;
        }
        match (self.kind, &self.options) {
            (AskedKind::Choice, None) => {
                return Err(bad(format!("{name} is a choice, so it needs options")));
            }
            (AskedKind::Choice, Some(options)) => {
                if options.is_empty() || options.len() > MAX_OPTIONS {
                    return Err(bad(format!("{name} needs 1 to {MAX_OPTIONS} options")));
                }
                let mut seen = HashSet::new();
                for option in options {
                    check_text(option, MAX_OPTION, &format!("{name}'s options"))?;
                    if !seen.insert(option) {
                        return Err(bad(format!("{name} has the same option twice")));
                    }
                }
            }
            (_, Some(_)) => return Err(bad(format!("{name} isn't a choice: leave out options"))),
            (_, None) => {}
        }
        // The value isn't repeated: it may be a secret that doesn't belong there.
        let Some(default) = &self.default else {
            return Ok(());
        };
        check_text(default, MAX_OPTION, &format!("{name}'s default"))?;
        match self.kind {
            AskedKind::Text => Ok(()),
            AskedKind::Choice if self.offers(default) => Ok(()),
            AskedKind::Choice => Err(bad(format!("{name}'s default isn't one of its options"))),
            _ => Err(bad(format!(
                "{name} can't have a default: only text and choice can, and a secret must never \
                 be in the parameters"
            ))),
        }
    }

    fn offers(&self, value: &str) -> bool {
        self.options.iter().flatten().any(|option| option == value)
    }

    /// The field to store, or `None` when it was left empty and may be.
    fn fill(&self, entered: Option<Entered>) -> Result<Option<FieldInput>, ApiError> {
        let name = &self.name;
        let (value, file) = entered.map_or((None, None), |entered| (entered.value, entered.file));
        let value = value.filter(|value| !value.trim().is_empty());
        if value.is_none() && file.is_none() {
            return if self.required {
                Err(bad(format!("{name} must be filled in")))
            } else {
                Ok(None)
            };
        }
        if file.as_ref().is_some_and(FileInput::is_empty) {
            return Err(bad(format!("{name}'s file is empty")));
        }
        if self.kind == AskedKind::Choice && value.as_ref().is_some_and(|value| !self.offers(value))
        {
            return Err(bad(format!("{name} must be one of its options")));
        }
        Ok(Some(FieldInput::new(
            name.clone(),
            self.kind.stored(),
            value,
            file,
        )))
    }
}

async fn check(
    _caller: Caller,
    input: Result<Json<UiCheck>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(input) = input?;
    // serde's message can quote a value, and a secret may have ended up in one.
    let params: Params = serde_json::from_value(input.params)
        .map_err(|_| bad("the parameters aren't as the UI's schema describes them"))?;
    params.check()?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveInput {
    /// The UI's, as the page got them.
    params: Params,
    values: Vec<Entered>,
    keep: KeepAs,
}

/// What the user entered in a field.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entered {
    name: String,
    #[serde(default)]
    value: Option<String>,
    #[serde(default)]
    file: Option<FileInput>,
}

/// `{ "temporary": { "expires_in": 3600 } }` or `{ "permanent": { "name": "gitlab-bot" } }`.
#[derive(Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
enum KeepAs {
    Temporary {
        /// In seconds.
        expires_in: i64,
    },
    /// A shared entry: agents can't read a personal one.
    Permanent { name: String },
}

#[derive(Serialize)]
struct Saved {
    /// For the page, to delete it when the agent didn't take the answer.
    id: String,
    answer: Answer,
}

/// What the agent hears, and the conversation keeps. Never a value.
#[derive(Serialize)]
struct Answer {
    status: &'static str,
    entry: String,
    /// Those that were filled in.
    fields: Vec<AnsweredField>,
    /// Only a temporary entry has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    expires_at: Option<String>,
}

#[derive(Serialize)]
struct AnsweredField {
    name: String,
    #[serde(rename = "type")]
    kind: AskedKind,
}

async fn save(
    State(state): State<AppState>,
    user: User,
    SecretJson(SaveInput {
        params,
        values,
        keep,
    }): SecretJson<SaveInput>,
) -> Result<(StatusCode, Json<Saved>), ApiError> {
    params.check()?;
    let mut entered = HashMap::new();
    for value in values {
        if !params.fields.iter().any(|field| field.name == value.name) {
            return Err(bad("there's a value for a field that wasn't asked for"));
        }
        if entered.insert(value.name.clone(), value).is_some() {
            return Err(bad("there are two values for the same field"));
        }
    }
    let mut inputs = Vec::new();
    let mut fields = Vec::new();
    for asked in &params.fields {
        if let Some(input) = asked.fill(entered.remove(&asked.name))? {
            inputs.push(input);
            fields.push(AnsweredField {
                name: asked.name.clone(),
                kind: asked.kind,
            });
        }
    }
    if inputs.is_empty() {
        return Err(bad("fill in at least one field"));
    }
    let (description, drafts) = check_content(&params.title, inputs)?;

    let (id, entry, expires_at) = match keep {
        KeepAs::Temporary { expires_in } => {
            let entry = save_temporary(&state, description, drafts, Some(expires_in)).await?;
            tracing::info!(
                user = user.0,
                name = short_name(&entry.name),
                "saved a requested temporary entry"
            );
            (entry.id, entry.name, Some(entry.expires_at))
        }
        KeepAs::Permanent { name } => {
            let name = name.trim().to_owned();
            check_name(&name, "a name")?;
            let draft = Draft {
                name,
                shared: true,
                folder_id: Patch::Missing,
                description,
                fields: drafts,
            };
            // A new one: a name that's taken is an error.
            let entry = store(&state)?.save(user, None, draft).await?;
            tracing::info!(user = user.0, name = entry.name, "saved a requested entry");
            (entry.id, entry.name, None)
        }
    };
    let answer = Answer {
        status: "saved",
        entry,
        fields,
        expires_at,
    };
    Ok((StatusCode::CREATED, Json(Saved { id, answer })))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use brxsys_tool_api::UI_PATH;
    use serde_json::Value;
    use tower::ServiceExt;

    use super::*;
    use crate::{app, store::Store};

    type Headers<'a> = &'a [(&'a str, &'a str)];

    const USER: Headers = &[("x-brxsys-user", "1"), ("x-brxsys-source-pkg", "vault")];
    const AGENT: Headers = &[("x-brxsys-source-pkg", "agent")];
    const FOR_USER: Headers = &[
        ("x-brxsys-user", "1"),
        ("x-brxsys-source-pkg", "environment-incus"),
        ("x-brxsys-for-user", "1"),
    ];
    const KEY: &str = "-----BEGIN KEY-----\nabc\n-----END KEY-----\n";

    struct Api {
        app: Router,
        store: Arc<Store>,
        _dir: tempfile::TempDir,
    }

    impl Api {
        async fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let store = Arc::new(Store::open(dir.path()).await.unwrap());
            let state = AppState {
                store: Ok(store.clone()),
                own_package: None,
            };
            Self {
                app: app(state, None),
                store,
                _dir: dir,
            }
        }

        async fn call(
            &self,
            caller: Headers<'_>,
            method: &str,
            path: &str,
            body: &Value,
        ) -> (u16, String) {
            let mut request = Request::builder().method(method).uri(path);
            for (name, value) in caller {
                request = request.header(*name, *value);
            }
            let request = request
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap();
            let response = self.app.clone().oneshot(request).await.unwrap();
            let status = response.status().as_u16();
            let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
            (status, String::from_utf8(body.to_vec()).unwrap())
        }

        async fn check(&self, params: Value) -> (u16, String) {
            let body = json!({ "params": params, "session": "1", "user": 1 });
            self.call(AGENT, "POST", "/ai/v1/ui/request/check", &body)
                .await
        }

        async fn save(&self, body: &Value) -> (u16, String) {
            self.call(USER, "POST", "/api/request", body).await
        }

        /// A field's value, as a VM reads it.
        async fn read(&self, entry: &str, field: &str) -> (u16, String) {
            let path = format!("/api/v1/entries/{entry}/{field}");
            self.call(AGENT, "GET", &path, &Value::Null).await
        }
    }

    fn json(text: &str) -> Value {
        serde_json::from_str(text).unwrap()
    }

    /// One field of each type.
    fn params() -> Value {
        json!({
            "title": "Login for staging",
            "reason": "To deploy",
            "fields": [
                { "name": "username", "type": "text", "default": "admin" },
                { "name": "password", "type": "secret", "label": "Password", "help": "The bot's" },
                { "name": "key", "type": "long_text" },
                { "name": "cert", "type": "file" },
                { "name": "region", "type": "choice", "options": ["eu", "us"], "default": "eu" },
                { "name": "note", "type": "text", "required": false },
            ],
            "name": "staging",
            "keep": "permanent",
        })
    }

    fn filled(keep: Value) -> Value {
        json!({
            "params": params(),
            "values": [
                { "name": "username", "value": "deploy-user" },
                { "name": "password", "value": " hunter2 " },
                { "name": "key", "value": KEY },
                { "name": "cert", "file": { "name": "my.pem", "type": "", "content": "YSBrZXk=" } },
                { "name": "region", "value": "us" },
                { "name": "note", "value": "" },
            ],
            "keep": keep,
        })
    }

    fn temporary() -> Value {
        json!({ "temporary": { "expires_in": 3600 } })
    }

    fn permanent(name: &str) -> Value {
        json!({ "permanent": { "name": name } })
    }

    /// The parameters with one changed: `path` is a JSON pointer to it, or to a new one.
    fn with(path: &str, value: Value) -> Value {
        let mut params = params();
        let (parent, key) = path.rsplit_once('/').unwrap();
        match params.pointer_mut(parent).unwrap() {
            Value::Array(items) => items[key.parse::<usize>().unwrap()] = value,
            object => object[key] = value,
        }
        params
    }

    #[tokio::test]
    async fn lists_the_ui_beside_the_other() {
        let api = Api::new().await;
        let (status, body) = api.call(AGENT, "GET", UI_PATH, &Value::Null).await;
        assert_eq!(status, 200);
        let uis: Vec<UiDefinition> = serde_json::from_str(&body).unwrap();
        let names: Vec<_> = uis
            .iter()
            .map(|ui| (ui.name.as_str(), ui.answers))
            .collect();
        assert_eq!(names, [("show", false), ("request", true)]);
        assert_eq!(uis[1].display, [Display::Block]);
    }

    #[tokio::test]
    async fn checks_the_parameters() {
        let api = Api::new().await;
        assert_eq!(api.check(params()).await, (204, String::new()));
        let least = json!({ "title": "A", "fields": [{ "name": "a", "type": "secret" }] });
        assert_eq!(api.check(least).await.0, 204);

        let field = |n: usize| json!({ "name": format!("f-{n}"), "type": "text" });
        let many: Vec<_> = (0..=MAX_FIELDS).map(field).collect();
        for (params, says) in [
            (json!({}), "schema"),
            (with("/other", json!(1)), "schema"),
            (with("/keep", json!("forever")), "schema"),
            (with("/title", json!(" ")), "the title must be"),
            (
                with("/title", json!("x".repeat(MAX_TITLE + 1))),
                "the title must be",
            ),
            (with("/reason", json!("")), "the reason must be"),
            (
                with("/name", json!("Not a name")),
                "the suggested name must be",
            ),
            (with("/name", json!("tmp-staging")), "can't start with tmp-"),
            (with("/fields", json!([])), "1 to 10 fields"),
            (with("/fields", json!(many)), "1 to 10 fields"),
            (
                with("/fields/0", json!({ "name": "x", "type": "password" })),
                "schema",
            ),
            (
                with("/fields/0", json!({ "name": "a b", "type": "text" })),
                "a field's name must",
            ),
            (
                with("/fields/0", json!({ "name": "key", "type": "text" })),
                "two fields named key",
            ),
            (
                with("/fields/0", json!({ "name": "x", "type": "choice" })),
                "needs options",
            ),
            (
                with(
                    "/fields/0",
                    json!({ "name": "x", "type": "choice", "options": [] }),
                ),
                "1 to 50 options",
            ),
            (
                with(
                    "/fields/0",
                    json!({ "name": "x", "type": "choice", "options": ["a", "a"] }),
                ),
                "same option twice",
            ),
            (
                with(
                    "/fields/0",
                    json!({ "name": "x", "type": "choice", "options": ["a"], "default": "b" }),
                ),
                "isn't one of its options",
            ),
            (
                with(
                    "/fields/0",
                    json!({ "name": "x", "type": "text", "options": ["a"] }),
                ),
                "isn't a choice",
            ),
            (
                with(
                    "/fields/0",
                    json!({ "name": "x", "type": "text", "label": "" }),
                ),
                "x's label must be",
            ),
        ] {
            let (status, body) = api.check(params.clone()).await;
            assert_eq!(status, 400, "{params}: {body}");
            assert!(body.contains(says), "{params}: {body}");
        }
        for kind in ["secret", "long_text", "file", "totp"] {
            let params = json!({ "name": "x", "type": kind, "default": "hunter2" });
            let (status, body) = api.check(with("/fields/0", params)).await;
            assert_eq!(status, 400);
            assert!(
                body.contains("can't have a default") && !body.contains("hunter2"),
                "{body}"
            );
        }
        let body = json!({ "params": params(), "session": "1" });
        let (status, _) = api
            .call(&[], "POST", "/ai/v1/ui/request/check", &body)
            .await;
        assert_eq!(status, 401);
    }

    #[tokio::test]
    async fn saves_each_type_and_answers_without_values() {
        let api = Api::new().await;
        for keep in [temporary(), permanent("staging")] {
            let (status, body) = api.save(&filled(keep.clone())).await;
            assert_eq!(status, 201, "{body}");
            for value in [
                "deploy-user",
                "hunter2",
                "BEGIN",
                "my.pem",
                "YSBr",
                "\"us\"",
            ] {
                assert!(!body.contains(value), "{value}: {body}");
            }
            let saved = json(&body);
            let answer = &saved["answer"];
            assert_eq!(answer["status"], "saved");
            assert_eq!(
                answer["fields"],
                json!([
                    { "name": "username", "type": "text" },
                    { "name": "password", "type": "secret" },
                    { "name": "key", "type": "long_text" },
                    { "name": "cert", "type": "file" },
                    { "name": "region", "type": "choice" },
                ])
            );
            let is_temporary = keep.get("temporary").is_some();
            assert_eq!(answer["expires_at"].is_string(), is_temporary);
            assert_eq!(
                answer.as_object().unwrap().len(),
                if is_temporary { 4 } else { 3 }
            );
            let entry = answer["entry"].as_str().unwrap();
            assert_eq!(entry.starts_with(PREFIX), is_temporary);
            // As they were typed.
            for (field, value) in [
                ("username", "deploy-user"),
                ("password", " hunter2 "),
                ("key", KEY),
                ("cert", "a key"),
                ("region", "us"),
            ] {
                assert_eq!(api.read(entry, field).await, (200, value.into()));
            }
            assert_eq!(api.read(entry, "note").await.0, 404);
            let found = crate::v1::find(&api.store, None, entry).await.unwrap();
            assert_eq!(found.body.description, "Login for staging");
            let kinds = found.body.fields.iter().map(|field| json!(field.kind));
            let kinds: Vec<_> = kinds.collect();
            assert_eq!(
                json!(kinds),
                json!(["text", "secret", "secret", "file", "text"])
            );

            // The page can take it back by its id.
            let path = if is_temporary { "temporary" } else { "entries" };
            let path = format!("/api/{path}/{}", saved["id"].as_str().unwrap());
            assert_eq!(api.call(USER, "DELETE", &path, &Value::Null).await.0, 204);
            assert_eq!(api.read(entry, "password").await.0, 404);
        }
    }

    #[tokio::test]
    async fn a_setup_key_is_saved_for_its_codes_and_never_answered() {
        const SETUP_KEY: &str = "JBSWY3DPEHPK3PXP";
        let api = Api::new().await;
        let otp = json!({ "name": "otp", "type": "totp" });
        let params = json!({ "title": "Login for staging", "fields": [otp] });
        assert_eq!(api.check(params.clone()).await.0, 204);
        let entering = |value: &str, keep: Value| {
            let values = json!([{ "name": "otp", "value": value }]);
            json!({ "params": params, "values": values, "keep": keep })
        };
        let link = format!("otpauth://totp/Example:bot?secret={SETUP_KEY}&digits=8");
        for (entered, digits, keep) in [
            (SETUP_KEY, 6, temporary()),
            (&link, 8, permanent("staging")),
        ] {
            let (status, body) = api.save(&entering(entered, keep)).await;
            assert_eq!(status, 201, "{body}");
            assert!(!body.contains(SETUP_KEY));
            let answer = &json(&body)["answer"];
            assert_eq!(answer["fields"], json!([otp]));
            let entry = answer["entry"].as_str().unwrap();
            let (status, code) = api.read(entry, "otp").await;
            assert_eq!((status, code.len()), (200, digits));
            assert!(code.bytes().all(|digit| digit.is_ascii_digit()));
        }

        let hotp = format!("otpauth://hotp/a?secret={SETUP_KEY}&counter=0");
        for (entered, says) in [
            (hotp.as_str(), "otp is for counter-based codes"),
            ("JBSWY3DPEHPK3PXP!", "otp isn't a valid setup key"),
            (" ", "otp must be filled in"),
        ] {
            let (status, body) = api.save(&entering(entered, temporary())).await;
            assert_eq!(status, 400);
            assert!(body.contains(says) && !body.contains(SETUP_KEY), "{body}");
        }
    }

    #[tokio::test]
    async fn a_taken_name_is_an_error() {
        let api = Api::new().await;
        assert_eq!(api.save(&filled(permanent("staging"))).await.0, 201);
        let mut other = filled(permanent("staging"));
        other["values"][1]["value"] = json!("other");
        let (status, body) = api.save(&other).await;
        assert_eq!(status, 409);
        assert!(
            body.contains("already a shared entry named staging"),
            "{body}"
        );
        assert!(!body.contains("other"));
        assert_eq!(
            api.read("staging", "password").await,
            (200, " hunter2 ".into())
        );
        assert_eq!(api.store.rows().await, (1, 1));

        // Of two at the same time, one is saved.
        let body = filled(permanent("twice"));
        let (a, b) = tokio::join!(api.save(&body), api.save(&body));
        let mut codes = [a.0, b.0];
        codes.sort();
        assert_eq!(codes, [201, 409]);
        assert_eq!(api.store.rows().await, (2, 2));
    }

    #[tokio::test]
    async fn refuses_what_was_not_asked_for() {
        let api = Api::new().await;
        let value = |index: usize, value: Value| {
            let mut body = filled(temporary());
            body["values"][index] = value;
            body
        };
        let mut nothing = filled(temporary());
        nothing["params"]["fields"] = json!([{ "name": "a", "type": "secret", "required": false }]);
        nothing["values"] = json!([]);
        let mut wrong = filled(temporary());
        wrong["params"]["fields"][4]["options"] = json!([]);
        for (body, says) in [
            (
                value(1, json!({ "name": "password" })),
                "password must be filled in",
            ),
            (
                value(1, json!({ "name": "password", "value": " \n" })),
                "password must be filled in",
            ),
            (
                value(3, json!({ "name": "cert" })),
                "cert must be filled in",
            ),
            (
                value(3, json!({ "name": "cert", "value": "hunter2" })),
                "cert is a file",
            ),
            (
                value(
                    3,
                    json!({ "name": "cert", "file": { "name": "my.pem", "content": "" } }),
                ),
                "cert's file is empty",
            ),
            (
                value(4, json!({ "name": "region", "value": "hunter2" })),
                "one of its options",
            ),
            (
                value(5, json!({ "name": "pin", "value": "hunter2" })),
                "wasn't asked for",
            ),
            (
                value(5, json!({ "name": "password", "value": "hunter2" })),
                "two values",
            ),
            (
                value(
                    1,
                    json!({ "name": "password", "value": "x".repeat(70_000) }),
                ),
                "longer than 64 KB",
            ),
            (nothing, "at least one"),
            (wrong, "1 to 50 options"),
            (
                filled(json!({ "temporary": { "expires_in": 60 } })),
                "expires_in must be",
            ),
            (
                filled(json!({ "temporary": { "expires_in": 8 * 86_400 } })),
                "expires_in must be",
            ),
            (filled(permanent("tmp-mine")), "names starting with tmp-"),
            (filled(permanent("")), "a name must be"),
        ] {
            let (status, answer) = api.save(&body).await;
            assert_eq!(status, 400, "{answer}");
            assert!(
                answer.contains(says) && !answer.contains("hunter2"),
                "{answer}"
            );
        }
        assert_eq!(api.save(&json!({})).await.0, 422);

        // Only the user in person.
        for caller in [AGENT, FOR_USER, &[]] {
            let (status, _) = api
                .call(caller, "POST", "/api/request", &filled(temporary()))
                .await;
            assert!(matches!(status, 401 | 403), "{status}");
        }
        assert_eq!(api.store.rows().await, (0, 0));
        assert_eq!(api.store.temporary.rows().await, (0, 0));
    }
}
