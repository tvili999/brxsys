//! The page's API: the entries a user sees, saving and deleting them, and a field's value or file.
//! Listing leaves secret values and files out; they're fetched one at a time.

use std::{
    collections::HashSet,
    sync::{Arc, LazyLock},
};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, State, rejection::JsonRejection},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{
    AppState,
    error::{ApiError, SecretJson},
    patch::Patch,
    setup_key_input,
    store::{Draft, DraftField, Entry, Field, FileInfo, Kind, NewFile, Store},
    totp::SetupKey,
    user::{User, UserOnOwnPage},
};

pub const MAX_NAME: usize = 64;
const MAX_DESCRIPTION: usize = 1024;
const MAX_FIELDS: usize = 32;
const MAX_VALUE: usize = 64 * 1024;
const MAX_FILE: usize = 1024 * 1024;
const MAX_FILE_NAME: usize = 255;
/// Room for a few files at their largest, as base64.
pub const MAX_BODY: usize = 16 * 1024 * 1024;

/// What entries' and fields' names look like.
pub const NAME_PATTERN: &str = "^[a-z0-9]+(-[a-z0-9]+)*$";

static NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(NAME_PATTERN).expect("the name pattern is valid"));

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/entries", get(list).post(create))
        .route("/entries/move", post(move_to_folder))
        .route("/entries/{id}", axum::routing::put(update).delete(delete))
        .route("/entries/{id}/fields/{field}", get(field))
        .route("/entries/{id}/fields/{field}/setup-key", get(setup_key))
        .layer(DefaultBodyLimit::max(MAX_BODY))
}

#[derive(Serialize)]
pub struct EntryView {
    id: String,
    name: String,
    shared: bool,
    /// A shared entry the user has a personal one of the same name for, which is used instead.
    overridden: bool,
    folder_id: Option<i64>,
    description: String,
    fields: Vec<FieldView>,
    created_at: String,
    updated_at: String,
}

#[derive(Serialize)]
pub struct FieldView {
    id: String,
    name: String,
    kind: Kind,
    /// Text fields' value; secrets are fetched on their own.
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    file: Option<FileView>,
}

#[derive(Serialize)]
struct FileView {
    name: String,
    #[serde(rename = "type")]
    content_type: String,
    size: usize,
}

pub fn view(entry: Entry, overridden: bool) -> EntryView {
    EntryView {
        id: entry.id,
        name: entry.name,
        shared: entry.owner.is_none(),
        overridden,
        folder_id: entry.folder_id,
        description: entry.body.description,
        fields: field_views(entry.body.fields),
        created_at: entry.created_at,
        updated_at: entry.updated_at,
    }
}

/// An entry's fields as the page lists them.
pub fn field_views(fields: Vec<Field>) -> Vec<FieldView> {
    fields
        .into_iter()
        .map(|field| FieldView {
            value: field.value.filter(|_| field.kind == Kind::Text),
            file: field.file.map(|file| FileView {
                name: file.name,
                content_type: file.content_type,
                size: file.size,
            }),
            id: field.id,
            name: field.name,
            kind: field.kind,
        })
        .collect()
}

pub fn store(state: &AppState) -> Result<&Arc<Store>, ApiError> {
    state
        .store
        .as_ref()
        .map_err(|err| ApiError::Unavailable(err.clone()))
}

async fn list(State(state): State<AppState>, user: User) -> Result<Json<Vec<EntryView>>, ApiError> {
    let entries = store(&state)?.list(Some(user)).await?;
    let personal: HashSet<String> = entries
        .iter()
        .filter(|entry| entry.owner.is_some())
        .map(|entry| entry.name.clone())
        .collect();
    Ok(Json(
        entries
            .into_iter()
            .map(|entry| {
                let overridden = entry.owner.is_none() && personal.contains(&entry.name);
                view(entry, overridden)
            })
            .collect(),
    ))
}

async fn create(
    State(state): State<AppState>,
    user: User,
    input: Result<SecretJson<EntryInput>, ApiError>,
) -> Result<(StatusCode, Json<EntryView>), ApiError> {
    let SecretJson(input) = input?;
    let entry = store(&state)?.save(user, None, input.check()?).await?;
    tracing::info!(user = user.0, name = entry.name, "created an entry");
    Ok((StatusCode::CREATED, Json(view(entry, false))))
}

async fn update(
    State(state): State<AppState>,
    user: User,
    Path(id): Path<String>,
    input: Result<SecretJson<EntryInput>, ApiError>,
) -> Result<Json<EntryView>, ApiError> {
    let store = store(&state)?;
    store.ensure_editable(user, &id).await?;
    let SecretJson(input) = input?;
    let entry = store.save(user, Some(&id), input.check()?).await?;
    tracing::info!(user = user.0, name = entry.name, "changed an entry");
    // Whether it's overridden is up to the list.
    Ok(Json(view(entry, false)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveInput {
    ids: HashSet<String>,
    #[serde(default)]
    folder_id: Patch<i64>,
}

async fn move_to_folder(
    State(state): State<AppState>,
    user: User,
    input: Result<Json<MoveInput>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(MoveInput { ids, folder_id }) = input?;
    let Patch::Set(folder) = folder_id else {
        return Err(bad("folder_id says where to: a folder, or null for none"));
    };
    if ids.is_empty() {
        return Err(bad("there's nothing to move"));
    }
    store(&state)?
        .move_all_to_folder(user, &ids, folder)
        .await?;
    tracing::info!(user = user.0, count = ids.len(), folder, "moved entries");
    Ok(StatusCode::NO_CONTENT)
}

async fn delete(
    State(state): State<AppState>,
    user: User,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    store(&state)?.delete(user, &id).await?;
    tracing::info!(user = user.0, %id, "deleted an entry");
    Ok(StatusCode::NO_CONTENT)
}

/// A field's value as `{ "value": ... }`, or a file field's contents as a download.
async fn field(
    State(state): State<AppState>,
    user: User,
    Path((id, field_id)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let store = store(&state)?;
    let entry = store.get(user, &id).await?;
    let field = entry.body.into_readable_field(&field_id)?;
    tracing::info!(
        user = user.0,
        entry = entry.name,
        field = field.name,
        "read a field"
    );
    if let Some(totp) = field.totp {
        return Ok(Json(totp.current_code()).into_response());
    }
    if let Some(file) = field.file {
        let content = store.file(&file).await?;
        return Ok(download(file, content));
    }
    Ok(Json(json!({ "value": field.value.unwrap_or_default() })).into_response())
}

#[derive(Serialize)]
pub struct SetupKeyView {
    setup_key: SetupKey,
}

impl SetupKeyView {
    pub fn of(field: &Field) -> Result<Self, ApiError> {
        match &field.totp {
            Some(totp) => Ok(Self {
                setup_key: totp.key.clone(),
            }),
            None => Err(ApiError::Missing(format!(
                "{} has no setup key",
                field.name
            ))),
        }
    }
}

async fn setup_key(
    State(state): State<AppState>,
    UserOnOwnPage(user): UserOnOwnPage,
    Path((id, field_id)): Path<(String, String)>,
) -> Result<Json<SetupKeyView>, ApiError> {
    let entry = store(&state)?.get(user, &id).await?;
    let field = entry.body.into_readable_field(&field_id)?;
    let view = SetupKeyView::of(&field)?;
    tracing::info!(
        user = user.0,
        entry = entry.name,
        field = field.name,
        "read a setup key"
    );
    Ok(Json(view))
}

/// A file field's contents, as it was uploaded.
pub fn download(file: FileInfo, content: Vec<u8>) -> Response {
    let disposition = format!("attachment; filename=\"{}\"", header_safe(&file.name));
    (
        [
            (header::CONTENT_TYPE, file.content_type),
            (header::CONTENT_DISPOSITION, disposition),
        ],
        content,
    )
        .into_response()
}

/// A file name that fits in a quoted header value.
fn header_safe(name: &str) -> String {
    name.chars()
        .map(|c| {
            let plain = (c.is_ascii_graphic() || c == ' ') && !matches!(c, '"' | '\\');
            if plain { c } else { '_' }
        })
        .collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EntryInput {
    name: String,
    shared: bool,
    #[serde(default)]
    folder_id: Patch<i64>,
    #[serde(default)]
    description: String,
    fields: Vec<FieldInput>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldInput {
    /// The field it changes; without a value or file, its value is kept.
    #[serde(default)]
    id: Option<String>,
    name: String,
    kind: Kind,
    #[serde(default)]
    value: Option<String>,
    #[serde(default)]
    file: Option<FileInput>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileInput {
    name: String,
    #[serde(rename = "type", default)]
    content_type: String,
    /// Base64.
    content: String,
}

impl FieldInput {
    /// A new field.
    pub fn new(name: String, kind: Kind, value: Option<String>, file: Option<FileInput>) -> Self {
        Self {
            id: None,
            name,
            kind,
            value,
            file,
        }
    }

    pub fn is_one_time_code(&self) -> bool {
        self.kind == Kind::Totp
    }

    /// A new secret field.
    pub fn secret(name: String, value: String) -> Self {
        Self::new(name, Kind::Secret, Some(value), None)
    }
}

pub fn bad(message: impl Into<String>) -> ApiError {
    ApiError::BadRequest(message.into())
}

pub fn check_name(name: &str, what: &str) -> Result<(), ApiError> {
    if name.len() > MAX_NAME || !NAME.is_match(name) {
        return Err(bad(format!(
            "{what} must be lowercase letters, digits and single hyphens, at most {MAX_NAME}: {name:?}"
        )));
    }
    Ok(())
}

impl EntryInput {
    fn check(self) -> Result<Draft, ApiError> {
        let name = self.name.trim().to_owned();
        check_name(&name, "a name")?;
        let (description, fields) = check_content(&self.description, self.fields)?;
        Ok(Draft {
            name,
            shared: self.shared,
            folder_id: self.folder_id,
            description,
            fields,
        })
    }
}

/// Checks an entry's description and fields.
pub fn check_content(
    description: &str,
    input: Vec<FieldInput>,
) -> Result<(String, Vec<DraftField>), ApiError> {
    let description = description.trim().to_owned();
    if description.chars().count() > MAX_DESCRIPTION {
        return Err(bad(format!(
            "the description is longer than {MAX_DESCRIPTION} characters"
        )));
    }
    if input.is_empty() || input.len() > MAX_FIELDS {
        return Err(bad(format!("an entry has 1 to {MAX_FIELDS} fields")));
    }
    let mut names = HashSet::new();
    let mut ids = HashSet::new();
    let mut fields = Vec::with_capacity(input.len());
    for field in input {
        let name = field.name.trim().to_owned();
        check_name(&name, "a field's name")?;
        if !names.insert(name.clone()) {
            return Err(bad(format!("there are two fields named {name}")));
        }
        if let Some(id) = &field.id
            && !ids.insert(id.clone())
        {
            return Err(bad("two fields have the same id"));
        }
        let file = match (field.kind, field.value.is_some(), field.file) {
            (Kind::File, false, Some(file)) => Some(file.check(&name)?),
            (Kind::File, false, None) => None,
            (Kind::File, true, _) => return Err(bad(format!("{name} is a file, not text"))),
            (_, _, Some(_)) => return Err(bad(format!("{name} is text, not a file"))),
            (_, _, None) => None,
        };
        if field
            .value
            .as_ref()
            .is_some_and(|value| value.len() > MAX_VALUE)
        {
            return Err(bad(format!(
                "{name} is longer than {} KB",
                MAX_VALUE / 1024
            )));
        }
        let (value, totp) = match (field.kind, field.value) {
            (Kind::Totp, Some(entered)) => {
                let totp = setup_key_input::parse(&entered)
                    .map_err(|refused| bad(format!("{name} {refused}")))?;
                (None, Some(totp))
            }
            (_, value) => (value, None),
        };
        fields.push(DraftField {
            id: field.id,
            name,
            kind: field.kind,
            value,
            file,
            totp,
        });
    }
    Ok((description, fields))
}

impl FileInput {
    pub fn is_empty(&self) -> bool {
        self.content.is_empty()
    }

    fn check(self, field: &str) -> Result<NewFile, ApiError> {
        let name = self.name.trim().to_owned();
        if name.is_empty() || name.len() > MAX_FILE_NAME || name.contains(['/', '\\']) {
            return Err(bad(format!("{field}'s file needs a plain file name")));
        }
        let content = BASE64
            .decode(self.content)
            .map_err(|_| bad(format!("{field}'s file isn't base64")))?;
        if content.len() > MAX_FILE {
            return Err(bad(format!("{field}'s file is larger than 1 MB")));
        }
        let content_type = match self.content_type.trim() {
            "" => "application/octet-stream".to_owned(),
            other if other.len() <= 255 && other.is_ascii() && !other.contains(['\r', '\n']) => {
                other.to_owned()
            }
            _ => return Err(bad(format!("{field}'s file type isn't valid"))),
        };
        Ok(NewFile {
            name,
            content_type,
            content,
        })
    }
}
