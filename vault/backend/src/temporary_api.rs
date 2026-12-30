//! Temporary entries' API.
//!
//! For the page, acting as the user (like the shared entries, every user sees them all):
//! - `GET /api/temporary`: what there is, without names, secrets and files.
//! - `POST /api/temporary`: creates one, with the fields of an ordinary entry.
//! - `DELETE /api/temporary/{id}`, and `GET /api/temporary/{id}/fields/{field}`.
//! - `POST /api/temporary/{id}/keep`: makes it an ordinary shared entry.
//!
//! For anything with a key, `POST /api/v1/temporary` creates one, and is all a package may write.
//! It's read by name like the others (see `v1`).

use axum::{
    Json, Router,
    body::Bytes,
    extract::{
        DefaultBodyLimit, Path, Query, State,
        rejection::{BytesRejection, JsonRejection, QueryRejection},
    },
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{
    AppState,
    entries::{
        EntryView, FieldInput, FieldView, MAX_BODY, SetupKeyView, bad, check_content, check_name,
        download, field_views, store, view,
    },
    error::{ApiError, SecretJson},
    store::DraftField,
    temporary::{TemporaryEntry, short_name},
    user::{Caller, User, UserOnOwnPage},
};

const MINUTE: i64 = 60;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
const DEFAULT_EXPIRES_IN: i64 = DAY;
const MIN_EXPIRES_IN: i64 = 5 * MINUTE;
const MAX_EXPIRES_IN: i64 = 7 * DAY;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/temporary", get(list).post(create))
        .route("/temporary/{id}", delete(remove))
        .route("/temporary/{id}/fields/{field}", get(field))
        .route("/temporary/{id}/fields/{field}/setup-key", get(setup_key))
        .route("/temporary/{id}/keep", post(keep))
        .route("/v1/temporary", post(create_with_key))
        .layer(DefaultBodyLimit::max(MAX_BODY))
}

/// One in the page's list. Its name isn't there: it's what gives access, and the page doesn't
/// need it.
#[derive(Serialize)]
struct TemporaryView {
    id: String,
    description: String,
    fields: Vec<FieldView>,
    created_at: String,
    expires_at: String,
}

/// The answer to creating one: how to read it, and never its values.
#[derive(Serialize)]
struct Created {
    name: String,
    expires_at: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TemporaryInput {
    #[serde(default)]
    description: String,
    fields: Vec<FieldInput>,
    /// In seconds.
    #[serde(default)]
    expires_in: Option<i64>,
}

impl TemporaryInput {
    async fn create(self, state: &AppState) -> Result<TemporaryEntry, ApiError> {
        let (description, fields) = check_content(&self.description, self.fields)?;
        save_temporary(state, description, fields, self.expires_in).await
    }
}

/// Creates one after checking how long it stays.
pub async fn save_temporary(
    state: &AppState,
    description: String,
    fields: Vec<DraftField>,
    expires_in: Option<i64>,
) -> Result<TemporaryEntry, ApiError> {
    let expires_in = expires_in.unwrap_or(DEFAULT_EXPIRES_IN);
    if !(MIN_EXPIRES_IN..=MAX_EXPIRES_IN).contains(&expires_in) {
        return Err(bad(format!(
            "expires_in must be {MIN_EXPIRES_IN} (5 minutes) to {MAX_EXPIRES_IN} (7 days) seconds"
        )));
    }
    store(state)?
        .temporary
        .create(description, fields, expires_in)
        .await
}

fn created(entry: TemporaryEntry) -> (StatusCode, Json<Created>) {
    (
        StatusCode::CREATED,
        Json(Created {
            name: entry.name,
            expires_at: entry.expires_at,
        }),
    )
}

async fn list(
    State(state): State<AppState>,
    _user: User,
) -> Result<Json<Vec<TemporaryView>>, ApiError> {
    let entries = store(&state)?.temporary.list().await?;
    Ok(Json(
        entries
            .into_iter()
            .map(|entry| TemporaryView {
                id: entry.id,
                description: entry.body.description,
                fields: field_views(entry.body.fields),
                created_at: entry.created_at,
                expires_at: entry.expires_at,
            })
            .collect(),
    ))
}

async fn create(
    State(state): State<AppState>,
    user: User,
    SecretJson(input): SecretJson<TemporaryInput>,
) -> Result<(StatusCode, Json<Created>), ApiError> {
    let entry = input.create(&state).await?;
    tracing::info!(
        user = user.0,
        name = short_name(&entry.name),
        "created a temporary entry"
    );
    Ok(created(entry))
}

async fn remove(
    State(state): State<AppState>,
    user: User,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    store(&state)?.temporary.delete(&id).await?;
    tracing::info!(user = user.0, %id, "deleted a temporary entry");
    Ok(StatusCode::NO_CONTENT)
}

/// A field's value as `{ "value": ... }`, or a file field's contents as a download.
async fn field(
    State(state): State<AppState>,
    user: User,
    Path((id, field_id)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let temporary = &store(&state)?.temporary;
    let entry = temporary.get(&id).await?;
    let field = entry.body.into_readable_field(&field_id)?;
    tracing::info!(
        user = user.0,
        entry = short_name(&entry.name),
        field = field.name,
        "read a temporary entry's field"
    );
    if let Some(totp) = field.totp {
        return Ok(Json(totp.current_code()).into_response());
    }
    if let Some(file) = field.file {
        let content = temporary.file(&file).await?;
        return Ok(download(file, content));
    }
    Ok(Json(json!({ "value": field.value.unwrap_or_default() })).into_response())
}

async fn setup_key(
    State(state): State<AppState>,
    UserOnOwnPage(user): UserOnOwnPage,
    Path((id, field_id)): Path<(String, String)>,
) -> Result<Json<SetupKeyView>, ApiError> {
    let entry = store(&state)?.temporary.get(&id).await?;
    let field = entry.body.into_readable_field(&field_id)?;
    let view = SetupKeyView::of(&field)?;
    tracing::info!(
        user = user.0,
        entry = short_name(&entry.name),
        field = field.name,
        "read a temporary entry's setup key"
    );
    Ok(Json(view))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeepInput {
    name: String,
}

async fn keep(
    State(state): State<AppState>,
    user: User,
    Path(id): Path<String>,
    input: Result<Json<KeepInput>, JsonRejection>,
) -> Result<(StatusCode, Json<EntryView>), ApiError> {
    let Json(input) = input?;
    let name = input.name.trim();
    check_name(name, "a name")?;
    let entry = store(&state)?.keep(user, &id, name).await?;
    tracing::info!(user = user.0, name = entry.name, "kept a temporary entry");
    // Whether it's overridden is up to the list.
    Ok((StatusCode::CREATED, Json(view(entry, false))))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawQuery {
    /// The secret field the body is the value of. Without it, the body is JSON.
    field: Option<String>,
    description: Option<String>,
    expires_in: Option<i64>,
}

/// Creates one from JSON or, with `?field=<name>`, from one secret as the raw body. The body's
/// content type doesn't matter: curl calls piped data a form.
async fn create_with_key(
    State(state): State<AppState>,
    caller: Caller,
    query: Result<Query<RawQuery>, QueryRejection>,
    body: Result<Bytes, BytesRejection>,
) -> Result<(StatusCode, Json<Created>), ApiError> {
    let Query(query) = query?;
    let body = body?;
    let entry = match query.field {
        Some(field) => {
            let input = FieldInput::secret(field, raw_value(&body)?);
            let (description, fields) =
                check_content(&query.description.unwrap_or_default(), vec![input])?;
            save_temporary(&state, description, fields, query.expires_in).await?
        }
        None if query.description.is_some() || query.expires_in.is_some() => {
            return Err(bad(
                "description and expires_in go in the JSON body, or need ?field= for a raw one",
            ));
        }
        None => {
            // serde's own message can quote a value.
            let input: TemporaryInput = serde_json::from_slice(&body).map_err(|err| {
                bad(format!(
                    "the body isn't as expected at line {}, column {}: it's JSON with fields \
                     (each a name, a kind, and a value or file), description and expires_in; to \
                     send one secret as it is, add ?field=<name>",
                    err.line(),
                    err.column()
                ))
            })?;
            if input.fields.iter().any(FieldInput::is_one_time_code) {
                return Err(bad("a one-time code can only be saved in the vault's page"));
            }
            input.create(&state).await?
        }
    };
    tracing::info!(
        %caller,
        name = short_name(&entry.name),
        "created a temporary entry"
    );
    Ok(created(entry))
}

/// A piped value. Commands end their output with a newline that isn't part of a password, so a
/// single line loses it; text of more lines, such as a key, stays as it is.
fn raw_value(body: &[u8]) -> Result<String, ApiError> {
    let text = std::str::from_utf8(body)
        .map_err(|_| bad("the value isn't UTF-8 text; send it as a file field"))?;
    let line = text
        .strip_suffix("\r\n")
        .or_else(|| text.strip_suffix('\n'))
        .filter(|line| !line.contains('\n'))
        .unwrap_or(text);
    // Most likely the command before the pipe failed.
    if line.is_empty() {
        return Err(bad("the body is empty: there's no value to store"));
    }
    Ok(line.to_owned())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use axum::{body::Body, http::Request};
    use serde_json::Value;
    use tower::ServiceExt;

    use super::*;
    use crate::{entries, store::Store, v1};

    type Headers<'a> = &'a [(&'a str, &'a str)];

    const USER: Headers = &[("x-brxsys-user", "1"), ("x-brxsys-source-pkg", "vault")];
    const PACKAGE: Headers = &[("x-brxsys-source-pkg", "environment-incus")];
    /// A VM naming the user through the system: still only the package.
    const FOR_USER: Headers = &[
        ("x-brxsys-user", "1"),
        ("x-brxsys-source-pkg", "environment-incus"),
        ("x-brxsys-for-user", "1"),
    ];

    struct Api {
        app: Router,
        store: Arc<Store>,
        dir: tempfile::TempDir,
    }

    impl Api {
        async fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let store = Arc::new(Store::open(dir.path()).await.unwrap());
            let api = entries::router().merge(v1::router()).merge(router());
            let app = Router::new().nest("/api", api).with_state(AppState {
                store: Ok(store.clone()),
                own_package: None,
            });
            Self { app, store, dir }
        }

        async fn call(
            &self,
            caller: Headers<'_>,
            method: &str,
            path: &str,
            body: impl Into<Body>,
        ) -> (u16, String) {
            let mut request = Request::builder().method(method).uri(path);
            for (name, value) in caller {
                request = request.header(*name, *value);
            }
            let request = request
                .header("content-type", "application/json")
                .body(body.into())
                .unwrap();
            let response = self.app.clone().oneshot(request).await.unwrap();
            let status = response.status().as_u16();
            let body = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            (status, String::from_utf8(body.to_vec()).unwrap())
        }

        async fn get(&self, caller: Headers<'_>, path: &str) -> (u16, String) {
            self.call(caller, "GET", path, "").await
        }

        /// Creates one as the package and returns its name.
        async fn create(&self, body: Value) -> String {
            let (status, body) = self
                .call(PACKAGE, "POST", "/api/v1/temporary", body.to_string())
                .await;
            assert_eq!(status, 201, "{body}");
            json(&body)["name"].as_str().unwrap().to_owned()
        }

        /// The page's list.
        async fn listed(&self) -> Value {
            let (status, body) = self.get(USER, "/api/temporary").await;
            assert_eq!(status, 200, "{body}");
            json(&body)
        }
    }

    fn json(text: &str) -> Value {
        serde_json::from_str(text).unwrap()
    }

    /// A login with a file: "a key", as base64.
    fn login() -> Value {
        json!({
            "description": "A login",
            "fields": [
                { "name": "username", "kind": "text", "value": "bot" },
                { "name": "password", "kind": "secret", "value": "hunter2" },
                { "name": "key", "kind": "file", "file": { "name": "id", "content": "YSBrZXk=" } },
            ],
        })
    }

    #[tokio::test]
    async fn a_package_creates_and_reads_by_name_only() {
        let api = Api::new().await;
        for caller in [PACKAGE, FOR_USER] {
            let (status, body) = api
                .call(caller, "POST", "/api/v1/temporary", login().to_string())
                .await;
            assert_eq!(status, 201);
            assert!(!body.contains("hunter2") && !body.contains("bot"));
            let created = json(&body);
            assert_eq!(created.as_object().unwrap().len(), 2);
            let entry = format!("/api/v1/entries/{}", created["name"].as_str().unwrap());

            for reader in [USER, PACKAGE, FOR_USER] {
                let (status, body) = api.get(reader, &entry).await;
                assert_eq!(status, 200);
                let read = json(&body);
                assert_eq!(read["fields"]["password"], "hunter2");
                assert_eq!(read["fields"]["key"]["size"], 5);
                assert_eq!(read["expires_at"], created["expires_at"]);
                let field = |name| format!("{entry}/{name}");
                let read = api.get(reader, &field("password")).await;
                assert_eq!(read, (200, "hunter2".into()));
                assert_eq!(api.get(reader, &field("key")).await, (200, "a key".into()));
                assert_eq!(api.get(reader, &field("pin")).await.0, 404);
                let (_, list) = api.get(reader, "/api/v1/entries").await;
                assert_eq!(list, "[]");
            }
        }

        // The rest is for users.
        let id = api.listed().await[0]["id"].as_str().unwrap().to_owned();
        let one = format!("/api/temporary/{id}");
        let keep = format!("{one}/keep");
        let field = format!("{one}/fields/x");
        let ordinary = json!({ "name": "github", "shared": true, "fields": login()["fields"] });
        for caller in [PACKAGE, FOR_USER, &[]] {
            for (method, path, body) in [
                ("GET", "/api/temporary", String::new()),
                ("POST", "/api/temporary", login().to_string()),
                ("DELETE", &one, String::new()),
                ("GET", &field, String::new()),
                ("POST", &keep, json!({ "name": "github" }).to_string()),
                ("POST", "/api/entries", ordinary.to_string()),
            ] {
                let (status, _) = api.call(caller, method, path, body).await;
                assert!(matches!(status, 401 | 403), "{method} {path}: {status}");
            }
        }
        for (method, path) in [
            ("GET", "/api/v1/temporary"),
            ("DELETE", "/api/v1/temporary"),
            ("DELETE", "/api/v1/entries/x"),
            ("PUT", "/api/v1/entries/x"),
            ("POST", "/api/v1/entries"),
        ] {
            assert_eq!(api.call(PACKAGE, method, path, "").await.0, 405);
        }
        let anonymous = api
            .call(&[], "POST", "/api/v1/temporary", login().to_string())
            .await;
        assert_eq!(anonymous.0, 401);
        assert_eq!(api.store.temporary.rows().await, (2, 2));
    }

    #[tokio::test]
    async fn takes_a_piped_secret() {
        let api = Api::new().await;
        let path = "/api/v1/temporary?field=password&description=For%20the%20db&expires_in=600";
        for (sent, stored) in [
            ("aGk+/w==\n", "aGk+/w=="),
            ("two words\r\n", "two words"),
            ("line 1\nline 2\n", "line 1\nline 2\n"),
        ] {
            let (status, body) = api.call(PACKAGE, "POST", path, sent).await;
            assert_eq!(status, 201, "{body}");
            assert!(!body.contains(stored));
            let name = json(&body)["name"].as_str().unwrap().to_owned();
            let read = api
                .get(PACKAGE, &format!("/api/v1/entries/{name}/password"))
                .await;
            assert_eq!(read, (200, stored.into()));
        }
        let listed = api.listed().await;
        assert_eq!(listed[0]["description"], "For the db");
        assert_eq!(listed[0]["fields"][0]["kind"], "secret");

        for (path, body) in [
            (path, Vec::new()),
            (path, b"\n".to_vec()),
            (path, vec![0xff, 0xfe]),
            (path, vec![b'x'; 64 * 1024 + 1]),
            ("/api/v1/temporary?field=No%20name", b"x".to_vec()),
            ("/api/v1/temporary?name=password", b"x".to_vec()),
            ("/api/v1/temporary?expires_in=600", b"x".to_vec()),
        ] {
            assert_eq!(api.call(PACKAGE, "POST", path, body).await.0, 400, "{path}");
        }
    }

    #[tokio::test]
    async fn an_expired_name_answers_like_a_wrong_one() {
        let api = Api::new().await;
        let name = api.create(login()).await;
        let id = api.listed().await[0]["id"].as_str().unwrap().to_owned();
        api.store.temporary.expire(&id).await;

        let wrong = "tmp-wrong";
        for field in ["", "/password", "/key"] {
            let expired = api
                .get(PACKAGE, &format!("/api/v1/entries/{name}{field}"))
                .await;
            let missing = api
                .get(PACKAGE, &format!("/api/v1/entries/{wrong}{field}"))
                .await;
            assert_eq!(expired.0, 404);
            assert_eq!(expired.1.replace(&name, wrong), missing.1);
        }
        assert_eq!(api.listed().await, json!([]));
        for (method, path) in [("DELETE", ""), ("POST", "/keep")] {
            let path = format!("/api/temporary/{id}{path}");
            let body = r#"{"name":"github"}"#;
            assert_eq!(api.call(USER, method, &path, body).await.0, 404);
        }
        // Not cleaned up yet.
        assert_eq!(api.store.temporary.rows().await, (1, 1));
    }

    #[tokio::test]
    async fn checks_the_input() {
        let api = Api::new().await;
        let with = |key: &str, value: Value| {
            let mut body = login();
            body[key] = value;
            body
        };
        let secret = |value: String| json!([{ "name": "a", "kind": "secret", "value": value }]);
        for body in [
            with("expires_in", json!(299)),
            with("expires_in", json!(7 * DAY + 1)),
            with("expires_in", json!(-1)),
            with("fields", json!([])),
            with("fields", json!([{ "name": "a", "kind": "secret" }])),
            with("fields", json!([{ "name": "a", "kind": "file" }])),
            with("fields", secret("x".repeat(64 * 1024 + 1))),
            with("description", json!("x".repeat(1025))),
            with("name", json!("tmp-mine")),
            // A value where it doesn't belong isn't repeated in the error.
            with("fields", json!("hunter2")),
        ] {
            for (caller, path) in [(PACKAGE, "/api/v1/temporary"), (USER, "/api/temporary")] {
                let (status, answer) = api.call(caller, "POST", path, body.to_string()).await;
                assert!(matches!(status, 400 | 422), "{path}: {status} {answer}");
                assert!(caller == USER || !answer.contains("hunter2"));
            }
        }
        for expires_in in [300, 7 * DAY] {
            api.create(with("expires_in", json!(expires_in))).await;
        }
    }

    #[tokio::test]
    async fn the_user_lists_reads_and_deletes_them() {
        let api = Api::new().await;
        let (status, body) = api
            .call(USER, "POST", "/api/temporary", login().to_string())
            .await;
        assert_eq!(status, 201);
        let name = json(&body)["name"].as_str().unwrap().to_owned();

        let listed = api.listed().await;
        let text = listed.to_string();
        assert!(!text.contains("hunter2") && !text.contains(&name));
        let entry = &listed[0];
        assert_eq!(entry["description"], "A login");
        assert_eq!(entry["fields"][0]["value"], "bot");
        let one = format!("/api/temporary/{}", entry["id"].as_str().unwrap());
        let field = |index: usize| {
            format!(
                "{one}/fields/{}",
                entry["fields"][index]["id"].as_str().unwrap()
            )
        };
        assert_eq!(
            api.get(USER, &field(1)).await,
            (200, r#"{"value":"hunter2"}"#.into())
        );
        assert_eq!(api.get(USER, &field(2)).await, (200, "a key".into()));

        assert_eq!(api.call(USER, "DELETE", &one, "").await.0, 204);
        assert_eq!(api.call(USER, "DELETE", &one, "").await.0, 404);
        assert_eq!(api.store.temporary.rows().await, (0, 0));
        let read = api.get(USER, &format!("/api/v1/entries/{name}")).await;
        assert_eq!(read.0, 404);
    }

    #[tokio::test]
    async fn keeps_one_under_a_free_name() {
        let api = Api::new().await;
        let name = api.create(login()).await;
        let id = api.listed().await[0]["id"].as_str().unwrap().to_owned();
        let keep = format!("/api/temporary/{id}/keep");
        let as_name = |name: &str| json!({ "name": name }).to_string();

        let taken = json!({
            "name": "taken",
            "shared": true,
            "fields": [{ "name": "token", "kind": "secret", "value": "mine" }],
        });
        let (status, _) = api
            .call(USER, "POST", "/api/entries", taken.to_string())
            .await;
        assert_eq!(status, 201);
        let (status, body) = api.call(USER, "POST", &keep, as_name("taken")).await;
        assert_eq!(status, 409);
        assert!(
            body.contains("already a shared entry named taken"),
            "{body}"
        );
        let token = api.get(USER, "/api/v1/entries/taken/token").await;
        assert_eq!(token, (200, "mine".into()));
        for bad in ["tmp-kept", "Not a name", ""] {
            assert_eq!(api.call(USER, "POST", &keep, as_name(bad)).await.0, 400);
        }
        // Still there, and only there.
        assert_eq!(api.store.temporary.rows().await, (1, 1));

        let (status, body) = api.call(USER, "POST", &keep, as_name("kept")).await;
        assert_eq!(status, 201, "{body}");
        assert_eq!(json(&body)["shared"], true);
        assert_eq!(api.store.temporary.rows().await, (0, 0));
        for (field, value) in [
            ("username", "bot"),
            ("password", "hunter2"),
            ("key", "a key"),
        ] {
            let read = api
                .get(PACKAGE, &format!("/api/v1/entries/kept/{field}"))
                .await;
            assert_eq!(read, (200, value.into()));
        }
        let old = api.get(PACKAGE, &format!("/api/v1/entries/{name}")).await;
        assert_eq!(old.0, 404);
    }

    #[tokio::test]
    async fn only_one_call_keeps_or_deletes_it() {
        let api = Api::new().await;
        for round in 0..10 {
            api.create(login()).await;
            let id = api.listed().await[0]["id"].as_str().unwrap().to_owned();
            let one = format!("/api/temporary/{id}");
            let keep = format!("{one}/keep");
            let body = |n: u8| json!({ "name": format!("kept-{round}-{n}") }).to_string();
            let before = api.store.rows().await;
            let (a, b, c, deleted) = tokio::join!(
                api.call(USER, "POST", &keep, body(1)),
                api.call(USER, "POST", &keep, body(2)),
                api.call(USER, "POST", &keep, body(3)),
                api.call(USER, "DELETE", &one, ""),
            );
            let kept = [&a, &b, &c].iter().filter(|call| call.0 == 201).count();
            let gone = [&a, &b, &c, &deleted]
                .iter()
                .filter(|call| call.0 == 404)
                .count();
            assert_eq!(kept + usize::from(deleted.0 == 204), 1);
            assert_eq!(gone, 3);
            // An entry and its file for the one that was kept, and nothing for the others.
            let kept = kept as i64;
            assert_eq!(api.store.rows().await, (before.0 + kept, before.1 + kept));
            assert_eq!(api.store.temporary.rows().await, (0, 0));
        }
    }

    #[tokio::test]
    async fn what_axum_refuses_is_an_error_like_the_others() {
        let api = Api::new().await;
        api.create(login()).await;
        let id = api.listed().await[0]["id"].as_str().unwrap().to_owned();
        let keep = format!("/api/temporary/{id}/keep");
        let raw = "/api/v1/temporary?field=password";
        let large = "x".repeat(MAX_BODY + 1);
        for (caller, path, body, expected) in [
            (PACKAGE, &format!("{raw}&expires_in=300.5"), "x", 400),
            (PACKAGE, &format!("{raw}&expires_in="), "x", 400),
            (PACKAGE, &format!("{raw}&field=pin"), "x", 400),
            (PACKAGE, &format!("{raw}&other=1"), "x", 400),
            (PACKAGE, &raw.to_owned(), &large, 413),
            (USER, &keep, "{}", 422),
            (USER, &keep, r#"{"name":1}"#, 422),
            (USER, &keep, "{", 400),
            (USER, &"/api/temporary".to_owned(), "{}", 422),
            (USER, &"/api/temporary".to_owned(), &large, 413),
        ] {
            let (status, answer) = api.call(caller, "POST", path, body.to_owned()).await;
            assert_eq!(status, expected, "{path}: {answer}");
            assert!(json(&answer)["error"].is_string(), "{path}: {answer}");
        }
    }

    #[tokio::test]
    async fn nothing_lands_in_what_backups_copy() {
        let api = Api::new().await;
        let name = api.create(login()).await;
        assert_eq!(api.store.rows().await, (0, 0));
        let has_name = |file: &str| {
            std::fs::read(api.dir.path().join(file))
                .unwrap_or_default()
                .windows(name.len())
                .any(|bytes| bytes == name.as_bytes())
        };
        assert!(has_name("temporary.db") || has_name("temporary.db-wal"));
        for file in ["vault.db", "vault.db-wal", "files.db", "files.db-wal"] {
            assert!(!has_name(file), "{file}");
        }
    }
}
