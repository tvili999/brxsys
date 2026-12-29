//! The servers and the users' accounts, in `gitlab.db` in the package's data dir. The tokens are
//! sealed with the key in `tokens.key` (see `crypto`), each bound to its user, its server and the
//! address it was connected for. They're only opened to call that address.

use std::{fmt, path::Path, time::Duration};

use reqwest::header::HeaderValue;
use serde::{Deserialize, Serialize};
use sqlx::{
    SqlitePool,
    migrate::Migrator,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};

use crate::crypto::Cipher;

static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// A personal access token. It can't be printed.
#[derive(Clone, Deserialize)]
pub struct Token(String);

impl Token {
    /// What a request sends, or None when it can't be a token at all.
    pub fn header(&self) -> Option<HeaderValue> {
        let text = self.0.trim();
        let possible =
            (1..=1000).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_graphic());
        let mut value = HeaderValue::from_str(text).ok().filter(|_| possible)?;
        value.set_sensitive(true);
        Some(value)
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token")
    }
}

#[derive(Clone, Debug, Serialize, sqlx::FromRow)]
pub struct Server {
    pub id: i64,
    pub name: String,
    pub address: String,
    /// How many users have an account connected.
    pub accounts: i64,
}

/// Whose token it is, as the server says.
#[derive(Clone, Debug, PartialEq, Serialize, sqlx::FromRow)]
pub struct Account {
    #[serde(skip)]
    pub server_id: i64,
    pub username: String,
    pub name: String,
    pub expires_at: Option<String>,
}

#[derive(Debug, PartialEq)]
pub enum Saved {
    Yes,
    /// The server isn't there any more.
    Missing,
    /// Another server has the address.
    Taken,
}

pub struct Store {
    db: SqlitePool,
    cipher: Cipher,
}

/// A failure of the database, as a sentence.
fn failed(err: sqlx::Error) -> String {
    format!("couldn't use the database: {err}")
}

fn is_taken(err: &sqlx::Error) -> bool {
    matches!(err, sqlx::Error::Database(err) if err.is_unique_violation())
}

/// What a sealed token is bound to.
fn aad(server: i64, user: i64, address: &str) -> String {
    format!("account:{server}:{user}:{address}")
}

impl Store {
    /// Opens the database and the key. A new key is made only while no tokens are stored: when there
    /// are some but no key, it fails rather than lose them.
    pub async fn open(dir: &Path) -> Result<Self, String> {
        tokio::fs::create_dir_all(dir)
            .await
            .map_err(|err| format!("couldn't create the data dir: {err}"))?;
        let path = dir.join("gitlab.db");
        let fail = |err: &dyn fmt::Display| format!("couldn't open {}: {err}", path.display());
        let options = SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true)
            .foreign_keys(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .busy_timeout(Duration::from_secs(5));
        let db = SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(options)
            .await
            .map_err(|err| fail(&err))?;
        MIGRATOR.run(&db).await.map_err(|err| fail(&err))?;
        let sealed = sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM accounts)")
            .fetch_one(&db)
            .await
            .map_err(failed)?;
        let cipher = Cipher::load(&dir.join("tokens.key"), !sealed)?;
        Ok(Self { db, cipher })
    }

    pub async fn servers(&self) -> Result<Vec<Server>, String> {
        sqlx::query_as(
            "SELECT id, name, address, \
             (SELECT count(*) FROM accounts WHERE server_id = servers.id) AS accounts \
             FROM servers ORDER BY name COLLATE NOCASE, id",
        )
        .fetch_all(&self.db)
        .await
        .map_err(failed)
    }

    pub async fn server(&self, id: i64) -> Result<Option<Server>, String> {
        let servers = self.servers().await?;
        Ok(servers.into_iter().find(|server| server.id == id))
    }

    pub async fn add(&self, name: &str, address: &str) -> Result<Saved, String> {
        let added = sqlx::query("INSERT INTO servers (name, address) VALUES (?, ?)")
            .bind(name)
            .bind(address)
            .execute(&self.db)
            .await;
        match added {
            Ok(_) => Ok(Saved::Yes),
            Err(err) if is_taken(&err) => Ok(Saved::Taken),
            Err(err) => Err(failed(err)),
        }
    }

    /// With another address, the accounts that were connected for the old one are gone.
    pub async fn change(&self, id: i64, name: &str, address: &str) -> Result<Saved, String> {
        let mut tx = self.db.begin().await.map_err(failed)?;
        let changed = sqlx::query("UPDATE servers SET name = ?, address = ? WHERE id = ?")
            .bind(name)
            .bind(address)
            .bind(id)
            .execute(&mut *tx)
            .await;
        match changed {
            Ok(done) if done.rows_affected() == 0 => return Ok(Saved::Missing),
            Ok(_) => {}
            Err(err) if is_taken(&err) => return Ok(Saved::Taken),
            Err(err) => return Err(failed(err)),
        }
        sqlx::query("DELETE FROM accounts WHERE server_id = ? AND address <> ?")
            .bind(id)
            .bind(address)
            .execute(&mut *tx)
            .await
            .map_err(failed)?;
        tx.commit().await.map_err(failed)?;
        Ok(Saved::Yes)
    }

    /// Removes the server with its accounts.
    pub async fn remove(&self, id: i64) -> Result<(), String> {
        sqlx::query("DELETE FROM servers WHERE id = ?")
            .bind(id)
            .execute(&self.db)
            .await
            .map_err(failed)?;
        Ok(())
    }

    /// The user's own accounts.
    pub async fn accounts(&self, user: i64) -> Result<Vec<Account>, String> {
        sqlx::query_as(
            "SELECT server_id, username, name, expires_at FROM accounts WHERE user_id = ?",
        )
        .bind(user)
        .fetch_all(&self.db)
        .await
        .map_err(failed)
    }

    /// The user's token for the server at this address, if they connected one for exactly that.
    pub async fn token(
        &self,
        server: i64,
        user: i64,
        address: &str,
    ) -> Result<Option<Token>, String> {
        let sealed: Option<Vec<u8>> = sqlx::query_scalar(
            "SELECT token FROM accounts WHERE server_id = ? AND user_id = ? AND address = ?",
        )
        .bind(server)
        .bind(user)
        .bind(address)
        .fetch_optional(&self.db)
        .await
        .map_err(failed)?;
        let Some(sealed) = sealed else {
            return Ok(None);
        };
        let plain = self.cipher.open(&aad(server, user, address), &sealed)?;
        let text = String::from_utf8(plain).map_err(|_| "a stored token is damaged".to_owned())?;
        Ok(Some(Token(text)))
    }

    /// Keeps the user's token in place of the one before. False when the server doesn't have the
    /// address any more that the token was checked at.
    pub async fn connect(
        &self,
        user: i64,
        address: &str,
        token: &Token,
        account: &Account,
    ) -> Result<bool, String> {
        let server = account.server_id;
        let sealed = self
            .cipher
            .seal(&aad(server, user, address), token.0.trim().as_bytes());
        let done = sqlx::query(
            "INSERT OR REPLACE INTO accounts \
             (server_id, user_id, address, token, username, name, expires_at) \
             SELECT id, ?, address, ?, ?, ?, ? FROM servers WHERE id = ? AND address = ?",
        )
        .bind(user)
        .bind(sealed)
        .bind(&account.username)
        .bind(&account.name)
        .bind(&account.expires_at)
        .bind(server)
        .bind(address)
        .execute(&self.db)
        .await
        .map_err(failed)?;
        Ok(done.rows_affected() > 0)
    }

    pub async fn disconnect(&self, server: i64, user: i64) -> Result<(), String> {
        sqlx::query("DELETE FROM accounts WHERE server_id = ? AND user_id = ?")
            .bind(server)
            .bind(user)
            .execute(&self.db)
            .await
            .map_err(failed)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: &str = "https://gitlab.example.com/";
    const THERE: &str = "https://git.example.org/";

    fn account(server_id: i64) -> Account {
        Account {
            server_id,
            username: "anna".into(),
            name: "Anna Example".into(),
            expires_at: Some("2027-03-01".into()),
        }
    }

    /// Whether the text is anywhere in the files of the dir: the database, its WAL, the key.
    fn on_disk(dir: &Path, text: &str) -> bool {
        std::fs::read_dir(dir).unwrap().any(|file| {
            let bytes = std::fs::read(file.unwrap().path()).unwrap();
            bytes
                .windows(text.len())
                .any(|part| part == text.as_bytes())
        })
    }

    async fn store(dir: &Path) -> Store {
        let store = Store::open(dir).await.unwrap();
        store.add("Example", HERE).await.unwrap();
        let token = Token(" glpat-very-secret\n".into());
        assert!(store.connect(7, HERE, &token, &account(1)).await.unwrap());
        store
    }

    #[tokio::test]
    async fn tokens_are_sealed_for_their_user_and_address() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path()).await;
        let found = store.token(1, 7, HERE).await.unwrap().unwrap();
        assert_eq!(found.0, "glpat-very-secret");
        assert_eq!(
            format!("{found:?} {:?}", found.header()),
            "Token Some(Sensitive)"
        );
        assert!(store.token(1, 8, HERE).await.unwrap().is_none());
        assert!(store.token(1, 7, THERE).await.unwrap().is_none());
        assert!(on_disk(dir.path(), "Anna Example"));
        assert!(!on_disk(dir.path(), "glpat-very-secret"));

        // Not even a changed database gets it to another address, or to another user.
        let change = |sql: &'static str| sqlx::query(sql).execute(&store.db);
        change("UPDATE accounts SET address = 'https://git.example.org/'")
            .await
            .unwrap();
        assert!(store.token(1, 7, THERE).await.is_err());
        change("UPDATE accounts SET address = 'https://gitlab.example.com/', user_id = 8")
            .await
            .unwrap();
        assert!(store.token(1, 8, HERE).await.is_err());

        // Without the key it doesn't start, rather than lose the tokens.
        drop(store);
        std::fs::remove_file(dir.path().join("tokens.key")).unwrap();
        assert!(Store::open(dir.path()).await.is_err());
    }

    #[tokio::test]
    async fn another_address_disconnects_and_another_name_doesnt() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path()).await;
        assert_eq!(store.change(1, "Renamed", HERE).await.unwrap(), Saved::Yes);
        assert_eq!(store.accounts(7).await.unwrap(), [account(1)]);
        assert_eq!(store.servers().await.unwrap()[0].accounts, 1);

        assert_eq!(store.change(1, "Renamed", THERE).await.unwrap(), Saved::Yes);
        assert!(store.accounts(7).await.unwrap().is_empty());
        // Nor does it come back with the address.
        store.change(1, "Renamed", HERE).await.unwrap();
        assert!(store.token(1, 7, HERE).await.unwrap().is_none());
        // A token that was checked at the address from before isn't kept.
        let token = Token("glpat-late".into());
        assert!(!store.connect(7, THERE, &token, &account(1)).await.unwrap());

        assert_eq!(store.add("Again", HERE).await.unwrap(), Saved::Taken);
        store.add("Other", THERE).await.unwrap();
        assert_eq!(store.change(2, "Other", HERE).await.unwrap(), Saved::Taken);
        assert_eq!(store.change(3, "None", HERE).await.unwrap(), Saved::Missing);
    }

    #[tokio::test]
    async fn accounts_go_with_their_server() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path()).await;
        store.remove(1).await.unwrap();
        assert!(store.accounts(7).await.unwrap().is_empty());
        store.add("Example", HERE).await.unwrap();
        assert_eq!(store.servers().await.unwrap()[0].id, 2);
    }
}
