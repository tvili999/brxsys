use std::{path::Path, str::FromStr, time::Duration};

use sqlx::{
    SqlitePool,
    migrate::Migrator,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};

static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// Opens `state.db` and brings its schema up to date. It lives in the data dir, so a snapshot
/// restore also rolls back the migrations of a newer version.
pub async fn open(path: &Path) -> Result<SqlitePool, sqlx::Error> {
    if let Some(dir) = path.parent() {
        tokio::fs::create_dir_all(dir).await?;
    }

    let options = SqliteConnectOptions::from_str("sqlite://")?
        .filename(path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(5));

    let pool = SqlitePoolOptions::new()
        .max_connections(8)
        .connect_with(options)
        .await?;
    MIGRATOR.run(&pool).await?;
    Ok(pool)
}

#[cfg(test)]
mod tests {
    use sqlx::{Connection, SqliteConnection};

    use super::*;
    use crate::metadata;

    /// Ids that were reused before are never handed out again, and a reused id's older history no
    /// longer points at the task that has it now.
    #[tokio::test]
    async fn ids_stop_being_reused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("board.db");
        let mut conn = SqliteConnection::connect_with(
            &SqliteConnectOptions::new()
                .filename(&path)
                .create_if_missing(true),
        )
        .await
        .unwrap();
        let migrations: Vec<_> = MIGRATOR.iter().take(2).collect();
        for migration in &migrations {
            sqlx::raw_sql(migration.sql.clone())
                .execute(&mut conn)
                .await
                .unwrap();
        }
        // Task 2 was deleted, and a new task reused its id; the history has both.
        sqlx::raw_sql(
            "INSERT INTO boards (id, name) VALUES (1, 'One');
             INSERT INTO columns (id, board_id, name, position) VALUES (1, 1, 'To do', 0);
             INSERT INTO task_types (id, board_id, name, color, icon, position) VALUES (1, 1, 'Task', 'green', 'check', 0);
             INSERT INTO events (board_id, task_id, kind, summary, actor, at) VALUES
                 (1, 2, 'task.created', 'added #2 “old”', 'me', '2026-01-01T00:00:00.000Z'),
                 (1, 2, 'task.deleted', 'deleted #2 “old”', 'me', '2026-01-02T00:00:00.000Z'),
                 (1, 7, 'task.deleted', 'deleted #7 “gone”', 'me', '2026-01-02T00:00:00.000Z'),
                 (1, 2, 'task.created', 'added #2 “new”', 'me', '2026-01-03T00:00:00.000Z');
             INSERT INTO tasks (id, board_id, column_id, type_id, position, title, created_by, created_at)
                 VALUES (2, 1, 1, 1, 0, 'new', 'me', '2026-01-03T00:00:00.000Z');",
        )
        .execute(&mut conn)
        .await
        .unwrap();
        record_applied(&mut conn, &migrations).await;
        conn.close().await.unwrap();

        let pool = open(&path).await.unwrap();
        let summaries: Vec<String> =
            sqlx::query_scalar("SELECT summary FROM events WHERE task_id = 2 ORDER BY id")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(summaries, ["added #2 “new”"]);
        // Past every id the history mentions, the deleted #7's too.
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO tasks (board_id, column_id, type_id, position, title, created_by)
             VALUES (1, 1, 1, 1, 'next', 'me') RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(id, 8);
        let problems: Vec<(String,)> = sqlx::query_as("PRAGMA foreign_key_check")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert!(problems.is_empty());
    }

    /// Records migrations as applied, as a real run would have.
    async fn record_applied(conn: &mut SqliteConnection, migrations: &[&sqlx::migrate::Migration]) {
        sqlx::query(
            "CREATE TABLE IF NOT EXISTS _sqlx_migrations (version BIGINT PRIMARY KEY,
                 description TEXT NOT NULL, installed_on TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
                 success BOOLEAN NOT NULL, checksum BLOB NOT NULL, execution_time BIGINT NOT NULL)",
        )
        .execute(&mut *conn)
        .await
        .unwrap();
        for migration in migrations {
            sqlx::query("INSERT INTO _sqlx_migrations VALUES (?, ?, CURRENT_TIMESTAMP, 1, ?, 0)")
                .bind(migration.version)
                .bind(&*migration.description)
                .bind(&*migration.checksum)
                .execute(&mut *conn)
                .await
                .unwrap();
        }
    }

    /// Shared task types become each board's own, and tasks keep their kind of type.
    #[tokio::test]
    async fn task_types_move_to_their_boards() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("board.db");
        let options = SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true)
            .foreign_keys(true);
        let mut conn = SqliteConnection::connect_with(&options).await.unwrap();
        let first = MIGRATOR.iter().next().unwrap();
        sqlx::raw_sql(first.sql.clone())
            .execute(&mut conn)
            .await
            .unwrap();
        sqlx::raw_sql(
            "INSERT INTO boards (id, name) VALUES (1, 'One'), (2, 'Two');
             INSERT INTO columns (id, board_id, name, position) VALUES (1, 1, 'To do', 0), (2, 2, 'To do', 0);
             INSERT INTO tasks (board_id, column_id, type_id, position, title, created_by) VALUES
                 (1, 1, (SELECT id FROM task_types WHERE name = 'Bug'), 0, 'a bug', 'me'),
                 (2, 2, (SELECT id FROM task_types WHERE name = 'Epic'), 0, 'an epic', 'me');",
        )
        .execute(&mut conn)
        .await
        .unwrap();
        record_applied(&mut conn, &[first]).await;
        conn.close().await.unwrap();

        let pool = open(&path).await.unwrap();
        let rows: Vec<(String, i64, String)> = sqlx::query_as(
            "SELECT t.title, ty.board_id, ty.name FROM tasks t JOIN task_types ty ON ty.id = t.type_id ORDER BY t.id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(
            rows,
            [
                ("a bug".into(), 1, "Bug".into()),
                ("an epic".into(), 2, "Epic".into())
            ]
        );
        let per_board: Vec<i64> = sqlx::query_scalar(
            "SELECT COUNT(*) FROM task_types GROUP BY board_id ORDER BY board_id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(per_board, [5, 5]);
        let problems: Vec<(String,)> = sqlx::query_as("PRAGMA foreign_key_check")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert!(problems.is_empty());
        let on: bool = sqlx::query_scalar("PRAGMA foreign_keys")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(on);
    }

    /// The tasks from before metadata are kept, and can have some.
    #[tokio::test]
    async fn tasks_from_before_metadata_can_have_some() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("board.db");
        let options = SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true);
        let mut conn = SqliteConnection::connect_with(&options).await.unwrap();
        let migrations: Vec<_> = MIGRATOR
            .iter()
            .take_while(|migration| migration.version < 20261228000000)
            .collect();
        for migration in &migrations {
            sqlx::raw_sql(migration.sql.clone())
                .execute(&mut conn)
                .await
                .unwrap();
        }
        sqlx::raw_sql(
            "INSERT INTO boards (id, name) VALUES (1, 'One');
             INSERT INTO columns (id, board_id, name, position) VALUES (1, 1, 'To do', 0);
             INSERT INTO task_types (id, board_id, name, color, icon, position) VALUES (1, 1, 'Task', 'green', 'check', 0);
             INSERT INTO tasks (id, board_id, column_id, type_id, position, title, created_by) VALUES (4, 1, 1, 1, 0, 'old', 'me');",
        )
        .execute(&mut conn)
        .await
        .unwrap();
        record_applied(&mut conn, &migrations).await;
        conn.close().await.unwrap();

        let pool = open(&path).await.unwrap();
        let mut conn = pool.acquire().await.unwrap();
        assert!(metadata::of_task(&mut conn, 4).await.unwrap().is_empty());
        metadata::store(&mut conn, 4, "mr", "1").await.unwrap();
        let title: String = sqlx::query_scalar(
            "SELECT title FROM tasks JOIN task_metadata ON task_id = id WHERE name = 'mr'",
        )
        .fetch_one(&mut *conn)
        .await
        .unwrap();
        assert_eq!(title, "old");
    }
}
