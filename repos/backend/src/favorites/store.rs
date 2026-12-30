use std::{
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use sqlx::{
    SqlitePool,
    migrate::Migrator,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};

use super::{Favorite, Project};

static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

pub struct Store {
    db: SqlitePool,
}

fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap_or_default().as_millis() as i64
}

impl Store {
    pub async fn open(dir: &Path) -> Result<Self, String> {
        let path = dir.join("repos.db");
        let fail =
            |error: &dyn std::fmt::Display| format!("can't open {}: {error}", path.display());
        tokio::fs::create_dir_all(dir)
            .await
            .map_err(|error| fail(&error))?;
        let options = SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .busy_timeout(Duration::from_secs(5));
        let db = SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(options)
            .await
            .map_err(|error| fail(&error))?;
        MIGRATOR.run(&db).await.map_err(|error| fail(&error))?;
        Ok(Self { db })
    }

    pub async fn list(&self, user: i64) -> sqlx::Result<Vec<Favorite>> {
        sqlx::query_as(
            "SELECT address, name, group_name AS \"group\", added_at FROM favorites \
             WHERE user_id = ? ORDER BY added_at, id",
        )
        .bind(user)
        .fetch_all(&self.db)
        .await
    }

    pub async fn add(
        &self,
        user: i64,
        project: &Project,
        added_at: Option<i64>,
    ) -> sqlx::Result<Favorite> {
        let now = now();
        sqlx::query_as(
            "INSERT INTO favorites (user_id, address, name, group_name, added_at) \
             VALUES (?, ?, ?, ?, ?) \
             ON CONFLICT (user_id, address) \
             DO UPDATE SET name = excluded.name, group_name = excluded.group_name \
             RETURNING address, name, group_name AS \"group\", added_at",
        )
        .bind(user)
        .bind(&project.address)
        .bind(&project.name)
        .bind(&project.group)
        .bind(added_at.map_or(now, |added_at| added_at.clamp(0, now)))
        .fetch_one(&self.db)
        .await
    }

    pub async fn follow(
        &self,
        user: i64,
        from: &str,
        project: &Project,
    ) -> sqlx::Result<Option<Favorite>> {
        sqlx::query_as(
            "UPDATE OR REPLACE favorites SET address = ?, name = ?, group_name = ? \
             WHERE user_id = ? AND address = ? \
             RETURNING address, name, group_name AS \"group\", added_at",
        )
        .bind(&project.address)
        .bind(&project.name)
        .bind(&project.group)
        .bind(user)
        .bind(from)
        .fetch_optional(&self.db)
        .await
    }

    pub async fn remove(&self, user: i64, address: &str) -> sqlx::Result<()> {
        sqlx::query("DELETE FROM favorites WHERE user_id = ? AND address = ?")
            .bind(user)
            .bind(address)
            .execute(&self.db)
            .await?;
        Ok(())
    }
}
