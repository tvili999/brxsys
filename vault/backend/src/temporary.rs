//! Temporary entries' storage: credentials needed for a short while, which delete themselves.
//!
//! They're in a database of their own, `temporary.db`, and never in `vault.db` or `files.db`:
//! backups copy those two by name and keep the copies for months, and with them would keep secrets
//! that should be gone. Don't add this file to a backup.
//!
//! An entry's name is made here and is what gives access to it, so it can't be guessed, and logs
//! only have its start (`short_name`). An expired entry is never returned, also before the clean-up
//! deleted it.

use std::{path::Path, sync::Arc};

use chacha20poly1305::aead::{OsRng, rand_core::RngCore};
use sqlx::{Sqlite, SqlitePool, Transaction, migrate::Migrator};

use crate::{
    crypto::Cipher,
    error::ApiError,
    store::{Body, DraftField, FileInfo, database, new_fields, new_id},
};

static TEMPORARY: Migrator = sqlx::migrate!("./migrations/temporary");

/// What temporary entries' names start with; ordinary ones can't.
pub const PREFIX: &str = "tmp-";
/// How many can exist at once.
pub const MAX_ENTRIES: i64 = 100;
/// The random part of a name: 5 bits a character, so 160.
const RANDOM_LEN: usize = 32;
const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
/// How much of the random part logs have. The rest still has more than 128 bits.
const LOGGED_LEN: usize = 4;

pub struct TemporaryEntry {
    pub id: String,
    pub name: String,
    pub body: Body,
    pub created_at: String,
    /// In UTC, as `2026-01-31T12:00:00Z`.
    pub expires_at: String,
}

type Row = (String, String, Vec<u8>, String, String);

/// The columns of the entries that haven't expired, as `Row` has them.
macro_rules! select {
    ($rest:literal) => {
        concat!(
            "SELECT id, name, body, strftime('%Y-%m-%dT%H:%M:%SZ', created_at), \
             strftime('%Y-%m-%dT%H:%M:%SZ', expires_at, 'unixepoch') \
             FROM entries WHERE expires_at > unixepoch()",
            $rest
        )
    };
}

/// Opens the database and deletes what expired while the vault wasn't running.
pub async fn open(dir: &Path) -> Result<SqlitePool, String> {
    let db = database(&dir.join("temporary.db"), &TEMPORARY, true).await?;
    clean_up(&db)
        .await
        .map_err(|err| format!("couldn't clean up the temporary entries: {err}"))?;
    Ok(db)
}

/// Deletes the expired entries with their files, and returns how many there were.
async fn clean_up(db: &SqlitePool) -> Result<u64, sqlx::Error> {
    let deleted = sqlx::query("DELETE FROM entries WHERE expires_at <= unixepoch()")
        .execute(db)
        .await?
        .rows_affected();
    truncate_log(db).await;
    Ok(deleted)
}

/// Empties the write-ahead log, which still has deleted rows as they were when they were written.
/// Best effort: while something reads, the next clean-up does it.
async fn truncate_log(db: &SqlitePool) {
    let result = sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(db)
        .await;
    if let Err(err) = result {
        tracing::warn!(%err, "couldn't empty the temporary entries' log");
    }
}

/// A temporary entry that's about to be deleted. Dropped, the entry stays.
pub struct Claim<'a> {
    tx: Transaction<'static, Sqlite>,
    db: &'a SqlitePool,
}

impl Claim<'_> {
    pub async fn delete(self) -> Result<(), ApiError> {
        self.tx.commit().await?;
        truncate_log(self.db).await;
        Ok(())
    }
}

pub struct Temporary {
    db: SqlitePool,
    cipher: Arc<Cipher>,
}

impl Temporary {
    pub fn new(db: SqlitePool, cipher: Arc<Cipher>) -> Self {
        Self { db, cipher }
    }

    /// Deletes the expired entries with their files.
    pub async fn clean_up(&self) {
        match clean_up(&self.db).await {
            Ok(0) => {}
            Ok(count) => tracing::info!(count, "deleted expired temporary entries"),
            Err(err) => tracing::warn!(%err, "couldn't delete the expired temporary entries"),
        }
    }

    /// Those that haven't expired, the first to expire first.
    pub async fn list(&self) -> Result<Vec<TemporaryEntry>, ApiError> {
        let rows: Vec<Row> = sqlx::query_as(select!(" ORDER BY expires_at, id"))
            .fetch_all(&self.db)
            .await?;
        rows.into_iter().map(|row| self.entry(row)).collect()
    }

    pub async fn find(&self, name: &str) -> Result<TemporaryEntry, ApiError> {
        let row: Option<Row> = sqlx::query_as(select!(" AND name = ?"))
            .bind(name)
            .fetch_optional(&self.db)
            .await?;
        self.entry(row.ok_or(ApiError::NotFound)?)
    }

    pub async fn get(&self, id: &str) -> Result<TemporaryEntry, ApiError> {
        let row: Option<Row> = sqlx::query_as(select!(" AND id = ?"))
            .bind(id)
            .fetch_optional(&self.db)
            .await?;
        self.entry(row.ok_or(ApiError::NotFound)?)
    }

    /// Creates one that expires in `expires_in` seconds, under a new name.
    pub async fn create(
        &self,
        description: String,
        fields: Vec<DraftField>,
        expires_in: i64,
    ) -> Result<TemporaryEntry, ApiError> {
        let (fields, files) = new_fields(fields, &[])?;
        let id = new_id();
        let body = Body {
            description,
            fields,
        };
        let sealed = self.cipher.seal(
            &entry_aad(&id),
            &serde_json::to_vec(&body).map_err(ApiError::internal)?,
        );

        let mut tx = self.db.begin().await?;
        // Counted in the statement that inserts, so calls at the same time can't pass the limit.
        let inserted = sqlx::query(
            "INSERT INTO entries (id, name, body, expires_at) \
             SELECT ?, ?, ?, unixepoch() + ? \
             WHERE (SELECT count(*) FROM entries WHERE expires_at > unixepoch()) < ?",
        )
        .bind(&id)
        .bind(new_name())
        .bind(sealed)
        .bind(expires_in)
        .bind(MAX_ENTRIES)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if inserted == 0 {
            return Err(ApiError::Conflict(format!(
                "there are already {MAX_ENTRIES} temporary entries; delete some or wait for them \
                 to expire"
            )));
        }
        for (file_id, content) in files {
            sqlx::query("INSERT INTO files (id, entry_id, content) VALUES (?, ?, ?)")
                .bind(&file_id)
                .bind(&id)
                .bind(self.cipher.seal(&file_aad(&file_id), &content))
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        self.get(&id).await
    }

    /// Deletes one with its files.
    pub async fn delete(&self, id: &str) -> Result<(), ApiError> {
        self.claim(id).await?.delete().await
    }

    /// Takes one to delete it. Until the claim is used or dropped, others that want to take it
    /// wait; then they don't find it, or get it if the claim was dropped.
    pub async fn claim(&self, id: &str) -> Result<Claim<'_>, ApiError> {
        let mut tx = self.db.begin().await?;
        // It has to be the first statement: it's what takes SQLite's write lock.
        let deleted = sqlx::query("DELETE FROM entries WHERE id = ? AND expires_at > unixepoch()")
            .bind(id)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        if deleted == 0 {
            return Err(ApiError::NotFound);
        }
        Ok(Claim { tx, db: &self.db })
    }

    /// A file field's contents.
    pub async fn file(&self, file: &FileInfo) -> Result<Vec<u8>, ApiError> {
        // Its entry may have expired since it was read.
        let content: Vec<u8> = sqlx::query_scalar(
            "SELECT content FROM files JOIN entries ON entries.id = entry_id \
             WHERE files.id = ? AND expires_at > unixepoch()",
        )
        .bind(&file.id)
        .fetch_optional(&self.db)
        .await?
        .ok_or(ApiError::NotFound)?;
        self.cipher
            .open(&file_aad(&file.id), &content)
            .map_err(ApiError::Internal)
    }

    fn entry(
        &self,
        (id, name, body, created_at, expires_at): Row,
    ) -> Result<TemporaryEntry, ApiError> {
        let body = self
            .cipher
            .open(&entry_aad(&id), &body)
            .and_then(|plain| serde_json::from_slice(&plain).map_err(|err| err.to_string()))
            .map_err(|err| ApiError::Internal(format!("temporary entry {id}: {err}")))?;
        Ok(TemporaryEntry {
            id,
            name,
            body,
            created_at,
            expires_at,
        })
    }

    #[cfg(test)]
    pub async fn stored_body(&self, id: &str) -> serde_json::Value {
        let sealed: Vec<u8> = sqlx::query_scalar("SELECT body FROM entries WHERE id = ?")
            .bind(id)
            .fetch_one(&self.db)
            .await
            .unwrap();
        serde_json::from_slice(&self.cipher.open(&entry_aad(id), &sealed).unwrap()).unwrap()
    }

    #[cfg(test)]
    pub async fn replace_body(&self, id: &str, body: &serde_json::Value) {
        let sealed = self
            .cipher
            .seal(&entry_aad(id), body.to_string().as_bytes());
        sqlx::query("UPDATE entries SET body = ? WHERE id = ?")
            .bind(sealed)
            .bind(id)
            .execute(&self.db)
            .await
            .unwrap();
    }

    /// Makes an entry expire now, without deleting it.
    #[cfg(test)]
    pub async fn expire(&self, id: &str) {
        sqlx::query("UPDATE entries SET expires_at = unixepoch() WHERE id = ?")
            .bind(id)
            .execute(&self.db)
            .await
            .unwrap();
    }

    /// How many rows there are, expired ones included: entries and files.
    #[cfg(test)]
    pub async fn rows(&self) -> (i64, i64) {
        sqlx::query_as("SELECT (SELECT count(*) FROM entries), (SELECT count(*) FROM files)")
            .fetch_one(&self.db)
            .await
            .unwrap()
    }
}

/// A name nobody can guess: `tmp-` and random lowercase letters and digits.
fn new_name() -> String {
    let mut random = [0u8; RANDOM_LEN];
    OsRng.fill_bytes(&mut random);
    let random = random.map(|byte| char::from(ALPHABET[usize::from(byte % 32)]));
    PREFIX.chars().chain(random).collect()
}

/// A temporary entry's name as logs may have it: its start, which tells entries apart but doesn't
/// give access.
pub fn short_name(name: &str) -> String {
    let start: String = name.chars().take(PREFIX.len() + LOGGED_LEN).collect();
    format!("{start}…")
}

fn entry_aad(id: &str) -> String {
    format!("temporary-entry:{id}")
}

fn file_aad(id: &str) -> String {
    format!("temporary-file:{id}")
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::store::{Kind, NewFile, Store};

    fn fields() -> Vec<DraftField> {
        vec![
            DraftField {
                id: None,
                name: "password".into(),
                kind: Kind::Secret,
                value: Some("hunter2".into()),
                file: None,
                totp: None,
            },
            DraftField {
                id: None,
                name: "key".into(),
                kind: Kind::File,
                value: None,
                file: Some(NewFile {
                    name: "id_ed25519".into(),
                    content_type: "text/plain".into(),
                    content: b"a key".to_vec(),
                }),
                totp: None,
            },
        ]
    }

    #[test]
    fn names_are_random() {
        let names: HashSet<String> = (0..1000).map(|_| new_name()).collect();
        assert_eq!(names.len(), 1000);
        let mut used = HashSet::new();
        for name in &names {
            let random = name.strip_prefix("tmp-").unwrap();
            assert_eq!(random.len(), RANDOM_LEN);
            used.extend(random.bytes());
        }
        // Every character turns up, and no others: 5 bits each.
        assert_eq!(used, ALPHABET.iter().copied().collect());
        const { assert!((RANDOM_LEN - LOGGED_LEN) * 5 >= 128) };
        assert_eq!(short_name("tmp-abcdefgh"), "tmp-abcd…");
    }

    #[tokio::test]
    async fn expired_ones_are_gone_before_and_after_the_clean_up() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.unwrap();
        let temporary = &store.temporary;
        let entry = temporary
            .create("A login".into(), fields(), 300)
            .await
            .unwrap();
        let other = temporary
            .create("Another".into(), fields(), 300)
            .await
            .unwrap();
        let file = entry.body.fields[1].file.clone().unwrap();
        assert_eq!(temporary.file(&file).await.unwrap(), b"a key");

        temporary.expire(&entry.id).await;
        let gone = |err: Option<ApiError>| matches!(err, Some(ApiError::NotFound));
        assert!(gone(temporary.find(&entry.name).await.err()));
        assert!(gone(temporary.get(&entry.id).await.err()));
        assert!(gone(temporary.file(&file).await.err()));
        assert!(gone(temporary.delete(&entry.id).await.err()));
        assert_eq!(temporary.list().await.unwrap().len(), 1);
        assert_eq!(temporary.rows().await, (2, 2));

        temporary.clean_up().await;
        assert_eq!(temporary.rows().await, (1, 1));
        assert!(temporary.find(&other.name).await.is_ok());

        // Also on start.
        temporary.expire(&other.id).await;
        drop(store);
        let store = Store::open(dir.path()).await.unwrap();
        assert_eq!(store.temporary.rows().await, (0, 0));
    }

    /// Deleted rows' bytes are in none of the database's files.
    #[tokio::test]
    async fn deleting_leaves_nothing_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.unwrap();
        let temporary = &store.temporary;
        let entry = temporary
            .create("A login".into(), fields(), 300)
            .await
            .unwrap();
        let sealed: Vec<u8> = sqlx::query_scalar("SELECT content FROM files")
            .fetch_one(&temporary.db)
            .await
            .unwrap();
        let on_disk = || {
            ["temporary.db", "temporary.db-wal"].iter().any(|name| {
                std::fs::read(dir.path().join(name))
                    .unwrap_or_default()
                    .windows(sealed.len())
                    .any(|bytes| bytes == sealed)
            })
        };
        assert!(on_disk());
        temporary.delete(&entry.id).await.unwrap();
        assert!(!on_disk());
    }

    #[tokio::test]
    async fn only_so_many_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.unwrap();
        let temporary = &store.temporary;
        let mut last = String::new();
        for _ in 0..MAX_ENTRIES {
            last = temporary
                .create(String::new(), fields(), 300)
                .await
                .unwrap()
                .id;
        }
        let full = temporary.create(String::new(), fields(), 300).await;
        assert!(matches!(full, Err(ApiError::Conflict(_))));
        assert_eq!(temporary.rows().await, (MAX_ENTRIES, MAX_ENTRIES));

        // Expired ones don't count, also before the clean-up.
        temporary.expire(&last).await;
        assert!(temporary.create(String::new(), fields(), 300).await.is_ok());
    }
}
