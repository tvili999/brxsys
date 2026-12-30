//! The API for reading secrets, for anything with a key: other packages, environments
//! (`BRX_URL`, `BRX_API_KEY`) and users' own tokens. It finds entries by name. The only thing it
//! writes is a new temporary entry (see `temporary_api`).
//! A user gets their own entry of a name if they have one, else the shared one. A caller without a
//! user, such as a package or a VM, only ever gets shared entries. A temporary entry is for anyone
//! who knows its name, and is never listed.
//!
//! - `GET /api/v1/entries`: what there is, without values.
//! - `GET /api/v1/entries/{name}`: an entry, with its text values and current one-time codes; files
//!   only described.
//! - `GET /api/v1/entries/{name}/{field}`: one field: the value as plain text, or the file. For a
//!   one-time code it's the current one, and `X-Code-Expires-In` says for how many seconds.
//!
//! Nothing here answers a one-time code's setup key.

use std::collections::{BTreeMap, HashSet};

use axum::{
    Json, Router,
    extract::{Path, State},
    http::header,
    response::{IntoResponse, Response},
    routing::get,
};
use serde::Serialize;

use crate::{
    AppState,
    entries::{download, store},
    error::ApiError,
    store::{Body, Kind, Store},
    temporary::{PREFIX, short_name},
    user::{Caller, User},
};

const CODE_EXPIRES_IN: &str = "x-code-expires-in";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/v1/entries", get(list))
        .route("/v1/entries/{name}", get(entry))
        .route("/v1/entries/{name}/{field}", get(field))
}

#[derive(Serialize)]
struct Listed {
    name: String,
    shared: bool,
    folder: Option<String>,
    description: String,
    fields: Vec<ListedField>,
}

#[derive(Serialize)]
struct ListedField {
    name: String,
    kind: Kind,
}

/// The entries the caller can read, one per name, without values.
async fn list(
    State(state): State<AppState>,
    caller: Caller,
) -> Result<Json<Vec<Listed>>, ApiError> {
    let entries = store(&state)?.list(caller.user()).await?;
    // Their own come first, so the first of a name is the one it means.
    let mut seen = HashSet::new();
    Ok(Json(
        entries
            .into_iter()
            .filter(|entry| seen.insert(entry.name.clone()))
            .map(|entry| Listed {
                shared: entry.owner.is_none(),
                folder: entry.folder_path,
                fields: entry
                    .body
                    .fields
                    .into_iter()
                    .map(|field| ListedField {
                        name: field.name,
                        kind: field.kind,
                    })
                    .collect(),
                name: entry.name,
                description: entry.body.description,
            })
            .collect(),
    ))
}

#[derive(Serialize)]
struct Read {
    name: String,
    shared: bool,
    folder: Option<String>,
    description: String,
    /// When a temporary entry deletes itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    expires_at: Option<String>,
    /// By name, so `jq -r .fields.token` gets one: text and secret fields as their value, one-time
    /// codes as the current one, file fields as what the file is (read it on its own).
    fields: BTreeMap<String, FieldValue>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum FieldValue {
    Text(String),
    File {
        file: String,
        #[serde(rename = "type")]
        content_type: String,
        size: usize,
    },
}

/// An entry with its values; files are only described.
async fn entry(
    State(state): State<AppState>,
    caller: Caller,
    Path(name): Path<String>,
) -> Result<Json<Read>, ApiError> {
    let entry = find(store(&state)?, caller.user(), &name).await?;
    tracing::info!(%caller, entry = entry.log_name(), "read an entry");
    let fields = entry
        .body
        .fields
        .into_iter()
        .filter(|field| !field.is_unknown())
        .map(|field| {
            let value = match (field.file, field.totp) {
                (Some(file), _) => FieldValue::File {
                    file: file.name,
                    content_type: file.content_type,
                    size: file.size,
                },
                (None, Some(totp)) => FieldValue::Text(totp.current_code().code),
                (None, None) => FieldValue::Text(field.value.unwrap_or_default()),
            };
            (field.name, value)
        })
        .collect();
    Ok(Json(Read {
        name: entry.name,
        shared: entry.shared,
        folder: entry.folder,
        description: entry.body.description,
        expires_at: entry.expires_at,
        fields,
    }))
}

/// One field: a value or the current one-time code as plain text (as it is, without a newline
/// added), or a file as it was uploaded.
async fn field(
    State(state): State<AppState>,
    caller: Caller,
    Path((name, field_name)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let store = store(&state)?;
    let entry = find(store, caller.user(), &name).await?;
    let log_name = entry.log_name();
    let temporary = entry.expires_at.is_some();
    let Some(field) = entry
        .body
        .fields
        .into_iter()
        .find(|field| field.name == field_name)
    else {
        return Err(ApiError::Missing(format!(
            "{name} has no field {field_name}"
        )));
    };
    field.ensure_readable()?;
    tracing::info!(%caller, entry = log_name, field = field.name, "read a field");
    if let Some(totp) = field.totp {
        let issued = totp.current_code();
        let expires_in = [(CODE_EXPIRES_IN, issued.expires_in.to_string())];
        return Ok((expires_in, plain_text(issued.code)).into_response());
    }
    if let Some(file) = field.file {
        let content = if temporary {
            let content = store.temporary.file(&file).await;
            content.map_err(|err| missing(err, &name))?
        } else {
            store.file(&file).await?
        };
        return Ok(download(file, content));
    }
    Ok(plain_text(field.value.unwrap_or_default()))
}

fn plain_text(text: String) -> Response {
    ([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], text).into_response()
}

/// An entry a name led to, ordinary or temporary.
pub struct Found {
    /// Its id among the ordinary ones or the temporary ones.
    pub id: String,
    pub name: String,
    pub shared: bool,
    pub folder: Option<String>,
    pub body: Body,
    /// Only a temporary entry has one.
    pub expires_at: Option<String>,
}

impl Found {
    /// Its name for logs: a temporary one's gives access, so only its start.
    fn log_name(&self) -> String {
        match self.expires_at {
            Some(_) => short_name(&self.name),
            None => self.name.clone(),
        }
    }
}

/// The entry a name means for `user`, or for a caller without one.
pub async fn find(store: &Store, user: Option<User>, name: &str) -> Result<Found, ApiError> {
    if name.starts_with(PREFIX) {
        match store.temporary.find(name).await {
            Ok(entry) => {
                return Ok(Found {
                    id: entry.id,
                    name: entry.name,
                    shared: true,
                    folder: None,
                    body: entry.body,
                    expires_at: Some(entry.expires_at),
                });
            }
            // It may be an ordinary one from before such names were taken.
            Err(ApiError::NotFound) => {}
            Err(err) => return Err(err),
        }
    }
    let entry = store
        .find(user, name)
        .await
        .map_err(|err| missing(err, name))?;
    Ok(Found {
        id: entry.id,
        name: entry.name,
        shared: entry.owner.is_none(),
        folder: entry.folder_path,
        body: entry.body,
        expires_at: None,
    })
}

/// Says which name isn't there.
fn missing(err: ApiError, name: &str) -> ApiError {
    match err {
        ApiError::NotFound => ApiError::Missing(format!("there's no entry named {name}")),
        err => err,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    use super::*;
    use crate::{
        patch::Patch,
        store::{Draft, DraftField, Store},
    };

    fn draft(shared: bool, token: &str) -> Draft {
        Draft {
            name: "github".into(),
            shared,
            folder_id: Patch::Missing,
            description: "GitHub".into(),
            fields: vec![
                DraftField {
                    id: None,
                    name: "user".into(),
                    kind: Kind::Text,
                    value: Some("bot".into()),
                    file: None,
                    totp: None,
                },
                DraftField {
                    id: None,
                    name: "token".into(),
                    kind: Kind::Secret,
                    value: Some(token.into()),
                    file: None,
                    totp: None,
                },
            ],
        }
    }

    /// Calls the API as the system's proxy would pass the caller on.
    async fn get(app: &Router, path: &str, caller: &[(&str, &str)]) -> (u16, String) {
        let mut request = Request::get(path);
        for (name, value) in caller {
            request = request.header(*name, *value);
        }
        let response = app
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status().as_u16();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (status, String::from_utf8(body.to_vec()).unwrap())
    }

    #[tokio::test]
    async fn reads_by_name_for_the_caller() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.unwrap();
        store
            .save(User(1), None, draft(true, "shared-token"))
            .await
            .unwrap();
        store
            .save(User(1), None, draft(false, "my-token"))
            .await
            .unwrap();
        let app = Router::new().nest("/api", router()).with_state(AppState {
            store: Ok(Arc::new(store)),
            own_package: None,
        });

        let user = [("x-brxsys-user", "1"), ("x-brxsys-source-pkg", "vault")];
        let other = [("x-brxsys-user", "2")];
        let package = [("x-brxsys-source-pkg", "environment-incus")];
        // A VM naming the user through the system: still only the package's view.
        let for_user = [
            ("x-brxsys-user", "1"),
            ("x-brxsys-source-pkg", "environment-incus"),
            ("x-brxsys-for-user", "1"),
        ];
        let field = "/api/v1/entries/github/token";

        // The value as it is, for $(curl ...).
        assert_eq!(get(&app, field, &user).await, (200, "my-token".into()));
        assert_eq!(get(&app, field, &other).await, (200, "shared-token".into()));
        assert_eq!(
            get(&app, field, &package).await,
            (200, "shared-token".into())
        );
        assert_eq!(
            get(&app, field, &for_user).await,
            (200, "shared-token".into())
        );

        let (status, body) = get(&app, "/api/v1/entries/github", &package).await;
        assert_eq!(status, 200);
        let entry: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(entry["shared"], true);
        assert_eq!(entry["fields"]["user"], "bot");
        assert_eq!(entry["fields"]["token"], "shared-token");

        // One per name, without values.
        let (_, body) = get(&app, "/api/v1/entries", &user).await;
        let list: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(list.as_array().unwrap().len(), 1);
        assert_eq!(list[0]["shared"], false);
        assert!(!body.contains("token\":\"") && !body.contains("my-token"));

        let (status, body) = get(&app, "/api/v1/entries/gitlab/token", &package).await;
        assert_eq!(
            (status, body.contains("no entry named gitlab")),
            (404, true)
        );
        let (status, body) = get(&app, "/api/v1/entries/github/pin", &package).await;
        assert_eq!(
            (status, body.contains("github has no field pin")),
            (404, true)
        );
        assert_eq!(get(&app, field, &[]).await.0, 401);
    }
}
