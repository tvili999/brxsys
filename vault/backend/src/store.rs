//! The vault's storage: entries in `vault.db`, file fields' contents in `files.db`, everything but
//! an entry's name, owner and folder sealed with the key in `vault.key`.
//!
//! A file is written before the entry that points to it and deleted after, so a crash in between
//! leaves only files no entry points to; they're swept on start.
//!
//! Entries that delete themselves are kept apart from both, see `temporary`.

use std::{collections::HashSet, path::Path, str::FromStr, sync::Arc, time::Duration};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use sqlx::{
    FromRow, SqlitePool,
    migrate::Migrator,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};

use crate::{
    crypto::Cipher,
    error::ApiError,
    folders::{Folders, begin_writing, ensure_target_exists},
    patch::Patch,
    temporary::{self, Temporary},
    totp::Totp,
    user::User,
};

static ENTRIES: Migrator = sqlx::migrate!("./migrations/vault");
static FILES: Migrator = sqlx::migrate!("./migrations/files");

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Shown as it is.
    Text,
    /// Hidden until revealed.
    Secret,
    File,
    Totp,
    #[serde(skip_deserializing)]
    Unknown,
}

impl Kind {
    fn is_text(self) -> bool {
        matches!(self, Self::Text | Self::Secret)
    }
}

/// What's sealed in an entry's row.
#[derive(PartialEq, Serialize, Deserialize)]
pub struct Body {
    pub description: String,
    pub fields: Vec<Field>,
}

impl Body {
    pub fn ensure_saving_loses_nothing(&self) -> Result<(), ApiError> {
        match self.fields.iter().find(|field| field.is_unknown()) {
            Some(field) => Err(ApiError::Unsupported(format!(
                "{} is a kind of field this version of the vault doesn't support, and saving the \
                 entry would lose it",
                field.name
            ))),
            None => Ok(()),
        }
    }

    pub fn into_readable_field(self, id: &str) -> Result<Field, ApiError> {
        let mut fields = self.fields.into_iter();
        let field = fields
            .find(|field| field.id == id)
            .ok_or(ApiError::NotFound)?;
        field.ensure_readable()?;
        Ok(field)
    }

    pub fn with_codes_unsupported(self) -> Self {
        let fields = self.fields.into_iter();
        Self {
            fields: fields.map(Field::with_code_unsupported).collect(),
            ..self
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Value")]
pub struct Field {
    /// Stays the same when the field is renamed, so a change can keep its value.
    pub id: String,
    pub name: String,
    pub kind: Kind,
    /// Text and secret fields' value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<FileInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub totp: Option<Totp>,
}

impl Field {
    fn unknown(id: String, name: String) -> Self {
        Self {
            id,
            name,
            kind: Kind::Unknown,
            value: None,
            file: None,
            totp: None,
        }
    }

    pub fn with_code_unsupported(self) -> Self {
        match self.kind {
            Kind::Totp => Self::unknown(self.id, self.name),
            _ => self,
        }
    }

    pub fn is_unknown(&self) -> bool {
        self.kind == Kind::Unknown
    }

    pub fn ensure_readable(&self) -> Result<(), ApiError> {
        if self.is_unknown() {
            return Err(ApiError::Unsupported(format!(
                "{} is a kind of field this version of the vault doesn't support",
                self.name
            )));
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct FieldOfKnownKind {
    id: String,
    name: String,
    kind: Kind,
    #[serde(default)]
    value: Option<String>,
    #[serde(default)]
    file: Option<FileInfo>,
    #[serde(default)]
    totp: Option<Totp>,
}

#[derive(Deserialize)]
struct FieldOfUnknownKind {
    id: String,
    name: String,
}

impl TryFrom<Value> for Field {
    type Error = serde_json::Error;

    fn try_from(stored: Value) -> Result<Self, Self::Error> {
        if Kind::deserialize(&stored["kind"]).is_err() {
            let FieldOfUnknownKind { id, name } = serde_json::from_value(stored)?;
            return Ok(Self::unknown(id, name));
        }
        let field: FieldOfKnownKind = serde_json::from_value(stored)?;
        Ok(Self {
            id: field.id,
            name: field.name,
            kind: field.kind,
            value: field.value,
            file: field.file,
            totp: field.totp,
        })
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct FileInfo {
    /// Its row in `files.db`; a new file gets a new one.
    pub id: String,
    pub name: String,
    pub content_type: String,
    pub size: usize,
}

pub struct Entry {
    pub id: String,
    pub name: String,
    /// `None` for a shared entry.
    pub owner: Option<i64>,
    pub folder_id: Option<i64>,
    pub folder_path: Option<String>,
    pub body: Body,
    pub created_at: String,
    pub updated_at: String,
}

/// An entry as it's saved, checked by the API.
pub struct Draft {
    pub name: String,
    pub shared: bool,
    pub folder_id: Patch<i64>,
    pub description: String,
    pub fields: Vec<DraftField>,
}

impl Entry {
    fn has_content(&self, row: &NewRow, body: &Body) -> bool {
        self.name == row.name && self.owner == row.owner && self.body == *body
    }
}

struct NewRow<'a> {
    id: &'a str,
    name: &'a str,
    owner: Option<i64>,
    folder_id: Patch<i64>,
    body: Vec<u8>,
}

impl NewRow<'_> {
    fn name_is_taken(&self, err: sqlx::Error) -> ApiError {
        match err.as_database_error() {
            Some(db) if db.is_unique_violation() => {
                let scope = if self.owner.is_none() {
                    "shared"
                } else {
                    "personal"
                };
                ApiError::Conflict(format!(
                    "there's already a {scope} entry named {}",
                    self.name
                ))
            }
            _ => err.into(),
        }
    }
}

pub struct DraftField {
    /// The field it changes; its value is kept when none is given.
    pub id: Option<String>,
    pub name: String,
    pub kind: Kind,
    pub value: Option<String>,
    pub file: Option<NewFile>,
    pub totp: Option<Totp>,
}

pub struct NewFile {
    pub name: String,
    pub content_type: String,
    pub content: Vec<u8>,
}

#[derive(FromRow)]
struct Row {
    id: String,
    name: String,
    owner: Option<i64>,
    folder_id: Option<i64>,
    folder_path: Option<String>,
    body: Vec<u8>,
    created_at: String,
    updated_at: String,
}

/// An entry's columns, as `Row` has them.
macro_rules! select {
    ($rest:literal) => {
        concat!(
            "SELECT id, name, owner, folder_id, body, created_at, updated_at, (
                 WITH RECURSIVE up(parent_id, path) AS (
                     SELECT parent_id, name FROM folders WHERE id = entries.folder_id
                     UNION ALL
                     SELECT folders.parent_id, folders.name || '/' || up.path
                     FROM folders JOIN up ON folders.id = up.parent_id
                 )
                 SELECT path FROM up WHERE parent_id IS NULL
             ) AS folder_path FROM entries",
            $rest
        )
    };
}

pub struct Store {
    entries: SqlitePool,
    files: SqlitePool,
    cipher: Arc<Cipher>,
    pub folders: Folders,
    pub temporary: Temporary,
}

impl Store {
    /// Opens the databases and the key. A new key is made only while nothing is stored: when
    /// there are entries but no key, it fails rather than lose them.
    pub async fn open(dir: &Path) -> Result<Self, String> {
        tokio::fs::create_dir_all(dir)
            .await
            .map_err(|err| format!("couldn't create the data dir: {err}"))?;
        let entries = database(&dir.join("vault.db"), &ENTRIES, false).await?;
        let files = database(&dir.join("files.db"), &FILES, false).await?;
        let temporary = temporary::open(dir).await?;
        let failed = |err: sqlx::Error| format!("couldn't read the vault: {err}");
        let empty = !sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM entries)")
            .fetch_one(&entries)
            .await
            .map_err(failed)?
            && !sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM files)")
                .fetch_one(&files)
                .await
                .map_err(failed)?
            && !sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM entries)")
                .fetch_one(&temporary)
                .await
                .map_err(failed)?;
        let cipher = Arc::new(Cipher::load(&dir.join("vault.key"), empty)?);
        let store = Self {
            folders: Folders::new(entries.clone()),
            entries,
            files,
            temporary: Temporary::new(temporary, cipher.clone()),
            cipher,
        };
        store.sweep().await;
        Ok(store)
    }

    /// The entries `user` sees, by name, their own first: the shared ones and their own. Without a
    /// user, the shared ones.
    pub async fn list(&self, user: Option<User>) -> Result<Vec<Entry>, ApiError> {
        // `owner = NULL` is never true, so without a user only the shared ones match.
        let rows: Vec<Row> = sqlx::query_as(select!(
            " WHERE owner IS NULL OR owner = ? ORDER BY name, owner IS NULL"
        ))
        .bind(user.map(|user| user.0))
        .fetch_all(&self.entries)
        .await?;
        rows.into_iter().map(|row| self.entry(row)).collect()
    }

    /// The entry a name means for `user`: their own if they have one, else the shared one. Without
    /// a user, the shared one.
    pub async fn find(&self, user: Option<User>, name: &str) -> Result<Entry, ApiError> {
        let row: Option<Row> = sqlx::query_as(select!(
            " WHERE name = ? AND (owner IS NULL OR owner = ?) ORDER BY owner IS NULL LIMIT 1"
        ))
        .bind(name)
        .bind(user.map(|user| user.0))
        .fetch_optional(&self.entries)
        .await?;
        self.entry(row.ok_or(ApiError::NotFound)?)
    }

    /// An entry `user` sees.
    pub async fn get(&self, user: User, id: &str) -> Result<Entry, ApiError> {
        let row: Option<Row> =
            sqlx::query_as(select!(" WHERE id = ? AND (owner IS NULL OR owner = ?)"))
                .bind(id)
                .bind(user.0)
                .fetch_optional(&self.entries)
                .await?;
        self.entry(row.ok_or(ApiError::NotFound)?)
    }

    pub async fn ensure_editable(&self, user: User, id: &str) -> Result<(), ApiError> {
        self.get(user, id).await?.body.ensure_saving_loses_nothing()
    }

    /// Creates an entry (`id` is `None`) or changes one `user` sees. A shared entry made personal
    /// becomes `user`'s.
    pub async fn save(
        &self,
        user: User,
        id: Option<&str>,
        draft: Draft,
    ) -> Result<Entry, ApiError> {
        let old = match id {
            Some(id) => Some(self.get(user, id).await?),
            None => None,
        };
        if let Some(old) = &old {
            old.body.ensure_saving_loses_nothing()?;
        }
        // One that had such a name before they were taken can keep it.
        if draft.name.starts_with(temporary::PREFIX)
            && old.as_ref().is_none_or(|entry| entry.name != draft.name)
        {
            return Err(ApiError::BadRequest(format!(
                "names starting with {} are for temporary entries",
                temporary::PREFIX
            )));
        }
        let old_fields = old.as_ref().map_or(&[][..], |entry| &entry.body.fields[..]);

        let (fields, new_files) = new_fields(draft.fields, old_fields)?;
        let kept: HashSet<&str> = fields
            .iter()
            .filter_map(|field| field.file.as_ref())
            .map(|file| file.id.as_str())
            .collect();
        let dropped: Vec<String> = old_fields
            .iter()
            .filter_map(|field| field.file.as_ref())
            .filter(|file| !kept.contains(file.id.as_str()))
            .map(|file| file.id.clone())
            .collect();

        for (file_id, content) in &new_files {
            sqlx::query("INSERT INTO files (id, content) VALUES (?, ?)")
                .bind(file_id)
                .bind(self.cipher.seal(&file_aad(file_id), content))
                .execute(&self.files)
                .await?;
        }

        let id = id.map_or_else(new_id, str::to_owned);
        let body = Body {
            description: draft.description,
            fields,
        };
        let sealed = self.cipher.seal(
            &entry_aad(&id),
            &serde_json::to_vec(&body).map_err(ApiError::internal)?,
        );
        let row = NewRow {
            id: &id,
            name: &draft.name,
            owner: (!draft.shared).then_some(user.0),
            folder_id: draft.folder_id,
            body: sealed,
        };
        let saved = match &old {
            Some(old) => {
                let content_is_same = old.has_content(&row, &body);
                self.update(row, content_is_same).await
            }
            None => self.insert(row).await,
        };
        if let Err(err) = saved {
            let ids: Vec<String> = new_files.into_iter().map(|(id, _)| id).collect();
            self.delete_files(&ids).await;
            return Err(err);
        }
        self.delete_files(&dropped).await;
        self.get(user, &id).await
    }

    async fn insert(&self, row: NewRow<'_>) -> Result<(), ApiError> {
        let mut tx = begin_writing(&self.entries).await?;
        let folder_id = match row.folder_id {
            Patch::Set(Some(folder)) => {
                ensure_target_exists(&mut tx, folder).await?;
                Some(folder)
            }
            Patch::Set(None) | Patch::Missing => None,
        };
        sqlx::query(
            "INSERT INTO entries (id, name, owner, folder_id, body) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(row.id)
        .bind(row.name)
        .bind(row.owner)
        .bind(folder_id)
        .bind(&row.body)
        .execute(&mut *tx)
        .await
        .map_err(|err| row.name_is_taken(err))?;
        tx.commit().await?;
        Ok(())
    }

    async fn update(&self, row: NewRow<'_>, content_is_same: bool) -> Result<(), ApiError> {
        let mut tx = begin_writing(&self.entries).await?;
        if let Patch::Set(folder) = row.folder_id {
            if let Some(folder) = folder {
                ensure_target_exists(&mut tx, folder).await?;
            }
            sqlx::query("UPDATE entries SET folder_id = ? WHERE id = ?")
                .bind(folder)
                .bind(row.id)
                .execute(&mut *tx)
                .await?;
        }
        if !content_is_same {
            sqlx::query(
                "UPDATE entries SET name = ?, owner = ?, body = ?, updated_at = CURRENT_TIMESTAMP \
                 WHERE id = ?",
            )
            .bind(row.name)
            .bind(row.owner)
            .bind(&row.body)
            .bind(row.id)
            .execute(&mut *tx)
            .await
            .map_err(|err| row.name_is_taken(err))?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn move_all_to_folder(
        &self,
        user: User,
        ids: &HashSet<String>,
        folder: Option<i64>,
    ) -> Result<(), ApiError> {
        let mut tx = begin_writing(&self.entries).await?;
        if let Some(folder) = folder {
            ensure_target_exists(&mut tx, folder).await?;
        }
        let moved = sqlx::query(
            "UPDATE entries SET folder_id = ?
             WHERE id IN (SELECT value FROM json_each(?)) AND (owner IS NULL OR owner = ?)",
        )
        .bind(folder)
        .bind(serde_json::to_string(ids).map_err(ApiError::internal)?)
        .bind(user.0)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if moved != ids.len() as u64 {
            return Err(ApiError::Missing(
                "one of the secrets isn't there any more, so nothing was moved".into(),
            ));
        }
        tx.commit().await?;
        Ok(())
    }

    /// Deletes an entry `user` sees, and its files.
    pub async fn delete(&self, user: User, id: &str) -> Result<(), ApiError> {
        let entry = self.get(user, id).await?;
        sqlx::query("DELETE FROM entries WHERE id = ?")
            .bind(id)
            .execute(&self.entries)
            .await?;
        let files: Vec<String> = entry
            .body
            .fields
            .into_iter()
            .filter_map(|field| field.file)
            .map(|file| file.id)
            .collect();
        self.delete_files(&files).await;
        Ok(())
    }

    /// Makes a temporary entry an ordinary shared one named `name`, and removes the temporary one.
    pub async fn keep(&self, user: User, id: &str, name: &str) -> Result<Entry, ApiError> {
        let body = self.temporary.get(id).await?.body;
        body.ensure_saving_loses_nothing()?;
        let mut fields = Vec::with_capacity(body.fields.len());
        for field in body.fields {
            let file = match field.file {
                Some(info) => Some(NewFile {
                    content: self.temporary.file(&info).await?,
                    name: info.name,
                    content_type: info.content_type,
                }),
                None => None,
            };
            fields.push(DraftField {
                id: None,
                name: field.name,
                kind: field.kind,
                value: field.value,
                file,
                totp: field.totp,
            });
        }
        let draft = Draft {
            name: name.to_owned(),
            shared: true,
            folder_id: Patch::Missing,
            description: body.description,
            fields,
        };
        // Claimed before it's saved, so of several calls that keep or delete it only one does. When
        // saving fails, the claim is dropped and the temporary one stays.
        let claim = self.temporary.claim(id).await?;
        let entry = self.save(user, None, draft).await?;
        // It's kept already, so this can't fail the call: at worst the temporary one stays until
        // it expires.
        if let Err(err) = claim.delete().await {
            tracing::warn!(%id, ?err, "couldn't delete a kept temporary entry");
        }
        Ok(entry)
    }

    /// A file field's contents.
    pub async fn file(&self, file: &FileInfo) -> Result<Vec<u8>, ApiError> {
        let (content,): (Vec<u8>,) = sqlx::query_as("SELECT content FROM files WHERE id = ?")
            .bind(&file.id)
            .fetch_optional(&self.files)
            .await?
            .ok_or_else(|| ApiError::internal(format!("file {} is missing", file.id)))?;
        self.cipher
            .open(&file_aad(&file.id), &content)
            .map_err(ApiError::Internal)
    }

    fn open_body<T: DeserializeOwned>(&self, id: &str, sealed: &[u8]) -> Result<T, ApiError> {
        self.cipher
            .open(&entry_aad(id), sealed)
            .and_then(|plain| serde_json::from_slice(&plain).map_err(|err| err.to_string()))
            .map_err(|err| ApiError::Internal(format!("entry {id}: {err}")))
    }

    fn entry(&self, row: Row) -> Result<Entry, ApiError> {
        let id = row.id;
        let body = self.open_body(&id, &row.body)?;
        Ok(Entry {
            id,
            name: row.name,
            owner: row.owner,
            folder_id: row.folder_id,
            folder_path: row.folder_path,
            body,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }

    #[cfg(test)]
    pub async fn pretend_all_were_updated_long_ago(&self) {
        sqlx::query("UPDATE entries SET updated_at = '2026-01-01 00:00:00'")
            .execute(&self.entries)
            .await
            .unwrap();
    }

    #[cfg(test)]
    pub async fn stored_body(&self, id: &str) -> Value {
        let sealed: Vec<u8> = sqlx::query_scalar("SELECT body FROM entries WHERE id = ?")
            .bind(id)
            .fetch_one(&self.entries)
            .await
            .unwrap();
        self.open_body(id, &sealed).unwrap()
    }

    #[cfg(test)]
    pub async fn replace_body(&self, id: &str, body: &Value) {
        let sealed = self
            .cipher
            .seal(&entry_aad(id), body.to_string().as_bytes());
        sqlx::query("UPDATE entries SET body = ? WHERE id = ?")
            .bind(sealed)
            .bind(id)
            .execute(&self.entries)
            .await
            .unwrap();
    }

    /// How many rows there are: entries and files.
    #[cfg(test)]
    pub async fn rows(&self) -> (i64, i64) {
        let entries = sqlx::query_scalar("SELECT count(*) FROM entries")
            .fetch_one(&self.entries)
            .await
            .unwrap();
        let files = sqlx::query_scalar("SELECT count(*) FROM files")
            .fetch_one(&self.files)
            .await
            .unwrap();
        (entries, files)
    }

    /// Best effort: a file left over is swept on the next start.
    async fn delete_files(&self, ids: &[String]) {
        for id in ids {
            let deleted = sqlx::query("DELETE FROM files WHERE id = ?")
                .bind(id)
                .execute(&self.files)
                .await;
            if let Err(err) = deleted {
                tracing::warn!(%id, %err, "couldn't delete a file");
            }
        }
    }

    /// Deletes files no entry points to. When an entry can't be read, it can't tell which those
    /// are, so it leaves them all.
    async fn sweep(&self) {
        let result: Result<(), ApiError> = async {
            let ids: Vec<String> = sqlx::query_scalar("SELECT id FROM files")
                .fetch_all(&self.files)
                .await?;
            let mut unused: HashSet<String> = ids.into_iter().collect();
            let rows: Vec<(String, Vec<u8>)> = sqlx::query_as("SELECT id, body FROM entries")
                .fetch_all(&self.entries)
                .await?;
            for (id, sealed) in rows {
                remove_mentioned(&mut unused, &self.open_body(&id, &sealed)?);
            }
            let unused: Vec<String> = unused.into_iter().collect();
            if !unused.is_empty() {
                tracing::info!(count = unused.len(), "deleting files no entry points to");
                self.delete_files(&unused).await;
            }
            Ok(())
        }
        .await;
        if let Err(err) = result {
            tracing::warn!(?err, "couldn't sweep the files");
        }
    }
}

fn remove_mentioned(ids: &mut HashSet<String>, stored: &Value) {
    match stored {
        Value::String(text) => {
            ids.remove(text);
        }
        Value::Array(items) => items.iter().for_each(|item| remove_mentioned(ids, item)),
        Value::Object(members) => members
            .values()
            .for_each(|member| remove_mentioned(ids, member)),
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

/// The fields as they're stored, and the new files' ids and contents. A field without a value or
/// file keeps that of the one it changes in `old_fields`.
#[allow(clippy::type_complexity)]
pub fn new_fields(
    draft_fields: Vec<DraftField>,
    old_fields: &[Field],
) -> Result<(Vec<Field>, Vec<(String, Vec<u8>)>), ApiError> {
    let mut fields = Vec::with_capacity(draft_fields.len());
    let mut new_files = Vec::new();
    for draft_field in draft_fields {
        let old = draft_field
            .id
            .as_deref()
            .and_then(|id| old_fields.iter().find(|field| field.id == id));
        let mut field = Field {
            id: old.map_or_else(new_id, |old| old.id.clone()),
            name: draft_field.name,
            kind: draft_field.kind,
            value: None,
            file: None,
            totp: None,
        };
        field.ensure_readable()?;
        if field.kind.is_text() {
            field.value = match (draft_field.value, old) {
                (Some(value), _) => Some(value),
                (None, Some(old)) if old.kind.is_text() => old.value.clone(),
                _ => {
                    return Err(ApiError::BadRequest(format!(
                        "{} needs a value",
                        field.name
                    )));
                }
            };
        } else if field.kind == Kind::Totp {
            let old = old.filter(|old| old.kind == Kind::Totp);
            let kept = || old.and_then(|old| old.totp.clone());
            field.totp = Some(draft_field.totp.or_else(kept).ok_or_else(|| {
                ApiError::BadRequest(format!(
                    "{} needs a setup key or an otpauth://totp/ link",
                    field.name
                ))
            })?);
        } else {
            field.file = match (draft_field.file, old) {
                (Some(file), _) => {
                    let info = FileInfo {
                        id: new_id(),
                        name: file.name,
                        content_type: file.content_type,
                        size: file.content.len(),
                    };
                    new_files.push((info.id.clone(), file.content));
                    Some(info)
                }
                (None, Some(old)) if old.kind == Kind::File => old.file.clone(),
                _ => return Err(ApiError::BadRequest(format!("{} needs a file", field.name))),
            };
        }
        fields.push(field);
    }
    Ok((fields, new_files))
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn entry_aad(id: &str) -> String {
    format!("entry:{id}")
}

fn file_aad(id: &str) -> String {
    format!("file:{id}")
}

/// Opens a database, creating it if needed. With `secure_delete`, SQLite overwrites what's deleted
/// with zeros.
pub async fn database(
    path: &Path,
    migrator: &Migrator,
    secure_delete: bool,
) -> Result<SqlitePool, String> {
    let failed = |err: &dyn std::fmt::Display| format!("couldn't open {}: {err}", path.display());
    let mut options = SqliteConnectOptions::from_str("sqlite://")
        .map_err(|err| failed(&err))?
        .filename(path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .busy_timeout(Duration::from_secs(5));
    if secure_delete {
        options = options.pragma("secure_delete", "ON");
    }
    let pool = SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(options)
        .await
        .map_err(|err| failed(&err))?;
    migrator.run(&pool).await.map_err(|err| failed(&err))?;
    Ok(pool)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(id: Option<&str>, name: &str, kind: Kind, value: Option<&str>) -> DraftField {
        DraftField {
            id: id.map(str::to_owned),
            name: name.into(),
            kind,
            value: value.map(str::to_owned),
            file: None,
            totp: None,
        }
    }

    fn file(id: Option<&str>, content: Option<&[u8]>) -> DraftField {
        DraftField {
            id: id.map(str::to_owned),
            name: "key".into(),
            kind: Kind::File,
            value: None,
            file: content.map(|content| NewFile {
                name: "id_ed25519".into(),
                content_type: "text/plain".into(),
                content: content.to_vec(),
            }),
            totp: None,
        }
    }

    fn draft(name: &str, shared: bool, fields: Vec<DraftField>) -> Draft {
        Draft {
            name: name.into(),
            shared,
            folder_id: Patch::Missing,
            description: "A login".into(),
            fields,
        }
    }

    fn by_name<'a>(entry: &'a Entry, name: &str) -> &'a Field {
        entry
            .body
            .fields
            .iter()
            .find(|field| field.name == name)
            .unwrap()
    }

    async fn files(store: &Store) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM files")
            .fetch_one(&store.files)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn keeps_values_and_replaces_files() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.unwrap();
        let me = User(1);

        let entry = store
            .save(
                me,
                None,
                draft(
                    "gitlab",
                    true,
                    vec![
                        text(None, "username", Kind::Text, Some("bot")),
                        text(None, "password", Kind::Secret, Some("hunter2")),
                        file(None, Some(b"first")),
                    ],
                ),
            )
            .await
            .unwrap();
        let password = by_name(&entry, "password").id.clone();
        let key = by_name(&entry, "key").clone();
        assert_eq!(
            store.file(key.file.as_ref().unwrap()).await.unwrap(),
            b"first"
        );

        // Renamed and without values: the values stay. A new file replaces the old one.
        let entry = store
            .save(
                me,
                Some(&entry.id),
                draft(
                    "gitlab",
                    true,
                    vec![
                        text(Some(&password), "token", Kind::Secret, None),
                        file(Some(&key.id), Some(b"second")),
                    ],
                ),
            )
            .await
            .unwrap();
        assert_eq!(by_name(&entry, "token").value.as_deref(), Some("hunter2"));
        let new_key = by_name(&entry, "key").file.clone().unwrap();
        assert_ne!(new_key.id, key.file.unwrap().id);
        assert_eq!(store.file(&new_key).await.unwrap(), b"second");
        assert_eq!(files(&store).await, 1);

        // A new field needs a value.
        let missing = store
            .save(
                me,
                Some(&entry.id),
                draft("gitlab", true, vec![text(None, "pin", Kind::Secret, None)]),
            )
            .await;
        assert!(matches!(missing, Err(ApiError::BadRequest(_))));

        store.delete(me, &entry.id).await.unwrap();
        assert_eq!(files(&store).await, 0);
    }

    #[tokio::test]
    async fn entries_from_before_folders_stay_as_they_were() {
        const BEFORE_FOLDERS: i64 = 20261111000000;
        let dir = tempfile::tempdir().unwrap();
        let options = SqliteConnectOptions::new()
            .filename(dir.path().join("vault.db"))
            .create_if_missing(true);
        let old = SqlitePool::connect_with(options).await.unwrap();
        ENTRIES.run_to(BEFORE_FOLDERS, &old).await.unwrap();
        let cipher = Cipher::load(&dir.path().join("vault.key"), true).unwrap();
        let sealed = cipher.seal(
            &entry_aad("a"),
            br#"{"description":"Old","fields":[{"id":"f","name":"token","kind":"secret","value":"x"}]}"#,
        );
        sqlx::query(
            "INSERT INTO entries (id, name, owner, body, updated_at) \
             VALUES ('a', 'github', 1, ?, '2026-01-02 00:00:00')",
        )
        .bind(&sealed)
        .execute(&old)
        .await
        .unwrap();
        old.close().await;

        let store = Store::open(dir.path()).await.unwrap();
        let entry = store.get(User(1), "a").await.unwrap();
        assert_eq!((entry.owner, entry.folder_id), (Some(1), None));
        assert_eq!(entry.updated_at, "2026-01-02 00:00:00");
        assert_eq!(by_name(&entry, "token").value.as_deref(), Some("x"));
        let body: Vec<u8> = sqlx::query_scalar("SELECT body FROM entries WHERE id = 'a'")
            .fetch_one(&store.entries)
            .await
            .unwrap();
        assert_eq!(body, sealed);
        assert!(store.folders.list().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn names_are_unique_per_scope() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.unwrap();
        let field = || vec![text(None, "token", Kind::Secret, Some("x"))];

        store
            .save(User(1), None, draft("github", true, field()))
            .await
            .unwrap();
        let again = store
            .save(User(2), None, draft("github", true, field()))
            .await;
        assert!(matches!(again, Err(ApiError::Conflict(_))));
        // Personal ones of the same name, one per user.
        let mine = store
            .save(User(1), None, draft("github", false, field()))
            .await
            .unwrap();
        store
            .save(User(2), None, draft("github", false, field()))
            .await
            .unwrap();

        assert_eq!(store.list(Some(User(1))).await.unwrap().len(), 2);
        assert_eq!(store.list(None).await.unwrap().len(), 1);

        // A name means the caller's own entry, else the shared one; without a user, the shared one.
        let found = |user| store.find(user, "github");
        assert_eq!(found(Some(User(1))).await.unwrap().id, mine.id);
        assert!(found(Some(User(3))).await.unwrap().owner.is_none());
        assert!(found(None).await.unwrap().owner.is_none());
        assert!(matches!(
            store.find(None, "gitlab").await,
            Err(ApiError::NotFound)
        ));
        assert!(matches!(
            store.get(User(2), &mine.id).await,
            Err(ApiError::NotFound)
        ));
        assert!(matches!(
            store.delete(User(2), &mine.id).await,
            Err(ApiError::NotFound)
        ));
    }

    #[tokio::test]
    async fn temporary_names_are_taken() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.unwrap();
        let me = User(1);
        let field = || vec![text(None, "token", Kind::Secret, Some("x"))];
        let refused = |result| matches!(result, Err(ApiError::BadRequest(_)));

        for shared in [true, false] {
            let new = store
                .save(me, None, draft("tmp-login", shared, field()))
                .await;
            assert!(refused(new));
        }
        let entry = store
            .save(me, None, draft("tmp", true, field()))
            .await
            .unwrap();
        let renamed = store
            .save(me, Some(&entry.id), draft("tmp-login", true, field()))
            .await;
        assert!(refused(renamed));

        // One from before can still be read and changed.
        sqlx::query("UPDATE entries SET name = 'tmp-old'")
            .execute(&store.entries)
            .await
            .unwrap();
        let changed = store
            .save(me, Some(&entry.id), draft("tmp-old", true, field()))
            .await;
        assert!(changed.is_ok());
        assert!(store.find(None, "tmp-old").await.is_ok());
    }

    #[tokio::test]
    async fn refuses_to_start_without_its_key() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.unwrap();
        let field = vec![text(None, "token", Kind::Secret, Some("x"))];
        store
            .save(User(1), None, draft("github", true, field))
            .await
            .unwrap();
        drop(store);

        std::fs::remove_file(dir.path().join("vault.key")).unwrap();
        let err = Store::open(dir.path()).await.err().unwrap();
        assert!(err.contains("missing"), "{err}");
        assert!(!dir.path().join("vault.key").exists());
    }

    #[tokio::test]
    async fn sweeps_files_no_entry_points_to() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.unwrap();
        let entry = store
            .save(
                User(1),
                None,
                draft("ssh", true, vec![file(None, Some(b"key"))]),
            )
            .await
            .unwrap();
        sqlx::query("INSERT INTO files (id, content) VALUES ('left-over', x'00')")
            .execute(&store.files)
            .await
            .unwrap();
        drop(store);

        let store = Store::open(dir.path()).await.unwrap();
        assert_eq!(files(&store).await, 1);
        let entry = store.get(User(1), &entry.id).await.unwrap();
        let file = by_name(&entry, "key").file.clone().unwrap();
        assert_eq!(store.file(&file).await.unwrap(), b"key");
    }
}
