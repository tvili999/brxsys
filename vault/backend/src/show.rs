//! The UI `show` for the agent's chat (the UI part of `brxsys-tool-api`): a secret in the agent's
//! reply, which the user reveals and copies there without its value going through the model. The
//! page is in the frontend's `src/show/`.
//!
//! - `POST /ai/v1/ui/show/check`: whether there's such an entry and field for the user.
//! - `POST /api/show`: what the page shows, as the user: the entry without secret values, which it
//!   fetches one at a time by id, like the vault's own page. The entry's name is in the body, not
//!   the address: a temporary one's gives access, and addresses end up in logs.

use axum::{
    Json, Router,
    extract::{State, rejection::JsonRejection},
    http::StatusCode,
    routing::post,
};
use brxsys_tool_api::{Display, UiCheck, UiDefinition};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{
    AppState,
    entries::{FieldView, MAX_NAME, bad, field_views, store},
    error::ApiError,
    user::{Caller, User},
    v1::{Found, find},
};

/// The path the agent calls.
pub fn router() -> Router<AppState> {
    Router::new().route("/ai/v1/ui/show/check", post(check))
}

/// The page's own, under `/api`.
pub fn api_router() -> Router<AppState> {
    Router::new().route("/show", post(show))
}

/// The UI's parameters.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    entry: String,
    #[serde(default)]
    field: Option<String>,
}

pub fn definition() -> UiDefinition {
    UiDefinition {
        name: "show".into(),
        description: "Shows the user a secret of the vault, which they reveal and copy without \
                      its value going through you: one field in the middle of a sentence, or an \
                      entry as a block."
            .into(),
        params: json!({
            "type": "object",
            "properties": {
                "entry": {
                    "type": "string",
                    "minLength": 1,
                    "maxLength": MAX_NAME,
                    "description": "The entry's name, of an ordinary or a temporary one.",
                },
                "field": {
                    "type": "string",
                    "minLength": 1,
                    "maxLength": MAX_NAME,
                    "description": "The one field to show. Give it for the middle of a \
                                    sentence; a block without it shows all fields.",
                },
            },
            "required": ["entry"],
            "additionalProperties": false,
        }),
        // Not in a folder: the build's page finds its files relative to its own address.
        path: "/show".into(),
        display: vec![Display::Inline, Display::Block],
        answers: false,
    }
}

/// Refuses an entry or a field the user can't see. The agent names the user the conversation is
/// with, whose personal entries count. Another package's word isn't taken for it: the answer tells
/// whether the user has an entry of that name.
async fn check(
    State(state): State<AppState>,
    caller: Caller,
    input: Result<Json<UiCheck>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(input) = input?;
    let params: Params = serde_json::from_value(input.params)
        .map_err(|_| bad("the parameters are entry, a name, and maybe field, another"))?;
    let named = input.user.filter(|_| caller.is_agent()).map(User);
    let user = caller.user().or(named);
    match resolve(&state, user, &params).await {
        Ok(_) => Ok(StatusCode::NO_CONTENT),
        // A 404 would mean there's no check.
        Err(ApiError::Missing(message)) => Err(bad(message)),
        Err(err) => Err(err),
    }
}

/// The entry, with only the field asked for if one was.
async fn resolve(state: &AppState, user: Option<User>, params: &Params) -> Result<Found, ApiError> {
    // As the schema says, which only the agent checks. The errors below repeat the names.
    for name in [Some(&params.entry), params.field.as_ref()]
        .into_iter()
        .flatten()
    {
        if name.is_empty() || name.chars().count() > MAX_NAME {
            return Err(bad(format!("a name is 1 to {MAX_NAME} characters long")));
        }
    }
    let mut entry = find(store(state)?, user, &params.entry).await?;
    if let Some(wanted) = &params.field {
        let names: Vec<&str> = entry.body.fields.iter().map(|f| f.name.as_str()).collect();
        if !names.contains(&wanted.as_str()) {
            let mut message = format!("{} has no field {wanted}", params.entry);
            // A personal entry's fields are the user's to tell.
            if entry.shared {
                message.push_str(&format!("; it has: {}", names.join(", ")));
            }
            return Err(ApiError::Missing(message));
        }
        entry.body.fields.retain(|field| field.name == *wanted);
    }
    Ok(entry)
}

#[derive(Serialize)]
struct Shown {
    id: String,
    /// An ordinary entry's; a temporary one's is made up and says nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    description: String,
    fields: Vec<FieldView>,
    /// Only a temporary entry has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    expires_at: Option<String>,
}

async fn show(
    State(state): State<AppState>,
    user: User,
    input: Result<Json<Params>, JsonRejection>,
) -> Result<Json<Shown>, ApiError> {
    let Json(params) = input?;
    let entry = resolve(&state, Some(user), &params).await?;
    Ok(Json(Shown {
        id: entry.id,
        name: entry.expires_at.is_none().then_some(entry.name),
        description: entry.body.description,
        fields: field_views(entry.body.fields),
        expires_at: entry.expires_at,
    }))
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
    use crate::{
        app,
        patch::Patch,
        store::{Draft, DraftField, Kind, NewFile, Store},
    };

    type Headers<'a> = &'a [(&'a str, &'a str)];

    const USER: Headers = &[("x-brxsys-user", "1"), ("x-brxsys-source-pkg", "vault")];
    const OTHER: Headers = &[("x-brxsys-user", "2"), ("x-brxsys-source-pkg", "vault")];
    const AGENT: Headers = &[("x-brxsys-source-pkg", "agent")];
    const FOR_USER: Headers = &[
        ("x-brxsys-user", "1"),
        ("x-brxsys-source-pkg", "environment-incus"),
        ("x-brxsys-for-user", "1"),
    ];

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
                own_package: Some("vault".into()),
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
            body: Value,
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

        async fn check(&self, user: Option<i64>, params: Value) -> (u16, String) {
            let body = json!({ "params": params, "session": "1", "user": user });
            self.call(AGENT, "POST", "/ai/v1/ui/show/check", body).await
        }

        async fn show(&self, caller: Headers<'_>, params: Value) -> (u16, String) {
            self.call(caller, "POST", "/api/show", params).await
        }

        /// An ordinary entry of user 1's, or a shared one.
        async fn save(&self, name: &str, shared: bool) {
            let draft = Draft {
                name: name.into(),
                shared,
                folder_id: Patch::Missing,
                description: "A login".into(),
                fields: fields(),
            };
            self.store.save(User(1), None, draft).await.unwrap();
        }

        /// A temporary entry's id and name.
        async fn temporary(&self) -> (String, String) {
            let temporary = &self.store.temporary;
            let entry = temporary.create("A login".into(), fields(), 600).await;
            let entry = entry.unwrap();
            (entry.id, entry.name)
        }
    }

    /// A text, a secret and a file: "a key".
    fn fields() -> Vec<DraftField> {
        let field = |name: &str, kind, value: Option<&str>| DraftField {
            id: None,
            name: name.into(),
            kind,
            value: value.map(str::to_owned),
            file: None,
            totp: None,
        };
        let mut key = field("key", Kind::File, None);
        key.file = Some(NewFile {
            name: "id".into(),
            content_type: "text/plain".into(),
            content: b"a key".to_vec(),
        });
        vec![
            field("username", Kind::Text, Some("bot")),
            field("password", Kind::Secret, Some("hunter2")),
            key,
        ]
    }

    fn json(text: &str) -> Value {
        serde_json::from_str(text).unwrap()
    }

    #[tokio::test]
    async fn lists_the_ui() {
        let api = Api::new().await;
        let (status, body) = api.call(AGENT, "GET", UI_PATH, Value::Null).await;
        assert_eq!(status, 200);
        let uis: Vec<UiDefinition> = serde_json::from_str(&body).unwrap();
        assert_eq!((uis[0].name.as_str(), uis[0].answers), ("show", false));
        assert_eq!(uis[0].display, [Display::Inline, Display::Block]);
    }

    #[tokio::test]
    async fn checks_the_entry_and_the_field_for_the_user() {
        let api = Api::new().await;
        api.save("github", true).await;
        api.save("mine", false).await;
        let (id, temporary) = api.temporary().await;

        for name in ["github", "mine", &temporary] {
            for params in [
                json!({ "entry": name }),
                json!({ "entry": name, "field": "key" }),
            ] {
                assert_eq!(api.check(Some(1), params).await, (204, String::new()));
            }
        }
        // Never a 404, which the agent takes for no check.
        let refused = async |user, params: Value, says: &str| {
            let (status, body) = api.check(user, params.clone()).await;
            assert_eq!(status, 400, "{params}: {body}");
            assert!(body.contains(says), "{params}: {body}");
            assert!(!body.contains("hunter2") && !body.contains("bot"));
        };
        let none = "no entry named";
        refused(Some(1), json!({ "entry": "gitlab" }), none).await;
        refused(Some(1), json!({ "entry": "tmp-wrong" }), none).await;
        // Someone else's personal entry is like one that isn't there.
        refused(Some(2), json!({ "entry": "mine" }), none).await;
        refused(None, json!({ "entry": "mine" }), none).await;
        let pin = |name: &str| json!({ "entry": name, "field": "pin" });
        let has = "has no field pin; it has: username, password, key";
        refused(Some(1), pin("github"), has).await;
        refused(Some(1), pin(&temporary), has).await;
        refused(Some(1), pin("mine"), "mine has no field pin\"").await;
        refused(Some(1), json!({}), "the parameters are").await;
        refused(Some(1), json!({ "entry": "github", "x": 1 }), "the param").await;
        api.store.temporary.expire(&id).await;
        refused(Some(1), json!({ "entry": temporary }), none).await;

        // Only the agent's word is taken for who the user is, and not in a call its model made.
        let body = json!({ "params": { "entry": "mine" }, "session": "1", "user": 1 });
        let for_user: Headers = &[
            ("x-brxsys-user", "2"),
            ("x-brxsys-source-pkg", "agent"),
            ("x-brxsys-for-user", "1"),
        ];
        for caller in [
            &[("x-brxsys-source-pkg", "environment-incus")],
            FOR_USER,
            for_user,
            OTHER,
        ] {
            let path = "/ai/v1/ui/show/check";
            let (status, said) = api.call(caller, "POST", path, body.clone()).await;
            assert_eq!(status, 400, "{caller:?}");
            assert!(said.contains(none), "{said}");
        }

        // Names out of bounds aren't repeated.
        let long = "a".repeat(MAX_NAME + 1);
        for params in [
            json!({ "entry": "" }),
            json!({ "entry": long }),
            json!({ "entry": "github", "field": "" }),
            json!({ "entry": "github", "field": long }),
        ] {
            assert_eq!(api.show(USER, params.clone()).await.0, 400);
            refused(Some(1), params, "a name is 1 to 64 characters long").await;
        }

        // Nobody without a key.
        let body = json!({ "params": { "entry": "github" }, "session": "1" });
        let (status, _) = api.call(&[], "POST", "/ai/v1/ui/show/check", body).await;
        assert_eq!(status, 401);
    }

    #[tokio::test]
    async fn shows_the_user_an_entry_without_its_secrets() {
        let api = Api::new().await;
        api.save("mine", false).await;
        let (_, temporary) = api.temporary().await;

        for (name, path) in [("mine", "entries"), (&temporary, "temporary")] {
            let (status, body) = api.show(USER, json!({ "entry": name })).await;
            assert_eq!(status, 200, "{body}");
            assert!(!body.contains("hunter2") && !body.contains(&temporary));
            let shown = json(&body);
            assert_eq!(shown["description"], "A login");
            assert_eq!(shown["fields"][0]["value"], "bot");
            assert_eq!(shown["fields"][2]["file"]["size"], 5);
            assert_eq!(shown["expires_at"].is_string(), path == "temporary");
            assert_eq!(shown["name"].is_string(), path == "entries");
            // The page reads the values by these ids.
            for (index, value) in [(1, r#"{"value":"hunter2"}"#), (2, "a key")] {
                let id = shown["id"].as_str().unwrap();
                let field = shown["fields"][index]["id"].as_str().unwrap();
                let path = format!("/api/{path}/{id}/fields/{field}");
                let read = api.call(USER, "GET", &path, Value::Null).await;
                assert_eq!(read, (200, value.into()));
            }

            let one = json!({ "entry": name, "field": "password" });
            let (_, body) = api.show(USER, one).await;
            assert_eq!(json(&body)["fields"].as_array().unwrap().len(), 1);
            let pin = json!({ "entry": name, "field": "pin" });
            assert_eq!(api.show(USER, pin).await.0, 404);
        }

        // Only the user in person, and only what they can read.
        let mine = json!({ "entry": "mine" });
        assert_eq!(api.show(OTHER, mine.clone()).await.0, 404);
        for caller in [AGENT, FOR_USER, &[]] {
            let (status, _) = api.show(caller, mine.clone()).await;
            assert!(matches!(status, 401 | 403), "{status}");
        }
        assert_eq!(api.show(USER, json!({})).await.0, 422);
    }

    #[tokio::test]
    async fn answers_with_values_are_not_cached() {
        let api = Api::new().await;
        api.save("github", true).await;
        let otp = json!([{ "name": "otp", "kind": "totp", "value": "JBSWY3DPEHPK3PXP" }]);
        let otp = json!({ "name": "otp", "shared": true, "fields": otp });
        let (status, _) = api.call(USER, "POST", "/api/entries", otp).await;
        assert_eq!(status, 201);
        let entries = api.store.list(None).await.unwrap();
        let fields = entries.iter().flat_map(|entry| {
            let ids = entry.body.fields.iter().map(|field| &field.id);
            ids.map(|field| format!("/api/entries/{}/fields/{field}", entry.id))
        });
        let otp = api.store.find(None, "otp").await.unwrap();
        let setup_key = format!(
            "/api/entries/{}/fields/{}/setup-key",
            otp.id, otp.body.fields[0].id
        );
        let by_name = ["/api/v1/entries/otp", "/api/v1/entries/otp/otp"].map(String::from);
        for path in fields.chain([setup_key]).chain(by_name) {
            let request = Request::get(path)
                .header("x-brxsys-user", "1")
                .header("x-brxsys-source-pkg", "vault");
            let request = request.body(Body::empty()).unwrap();
            let response = api.app.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status(), 200);
            assert_eq!(response.headers()["cache-control"], "no-store");
        }
    }

    #[tokio::test]
    async fn an_expired_deleted_or_kept_one_is_gone() {
        let api = Api::new().await;
        for how in ["expired", "deleted", "kept"] {
            let (id, name) = api.temporary().await;
            let params = json!({ "entry": name });
            assert_eq!(api.show(USER, params.clone()).await.0, 200);
            match how {
                "expired" => api.store.temporary.expire(&id).await,
                "deleted" => api.store.temporary.delete(&id).await.unwrap(),
                _ => drop(api.store.keep(User(1), &id, "kept").await.unwrap()),
            }
            assert_eq!(api.show(USER, params).await.0, 404, "{how}");
        }
    }
}
