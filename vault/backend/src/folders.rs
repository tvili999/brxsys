use serde::Serialize;
use sqlx::{FromRow, Sqlite, SqliteConnection, SqlitePool, Transaction};

use crate::{error::ApiError, patch::Patch};

const MAX_NAME: usize = 64;
const LINE_SEPARATORS: [char; 2] = ['\u{2028}', '\u{2029}'];

#[derive(Serialize, FromRow, Debug, PartialEq)]
pub struct Folder {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub name: String,
}

pub struct Folders {
    db: SqlitePool,
}

impl Folders {
    pub fn new(db: SqlitePool) -> Self {
        Self { db }
    }

    pub async fn list(&self) -> Result<Vec<Folder>, ApiError> {
        Ok(
            sqlx::query_as("SELECT id, parent_id, name FROM folders ORDER BY id")
                .fetch_all(&self.db)
                .await?,
        )
    }

    pub async fn create(&self, name: &str, parent: Option<i64>) -> Result<Folder, ApiError> {
        let name = checked_name(name)?;
        let mut tx = begin_writing(&self.db).await?;
        if let Some(parent) = parent {
            ensure_target_exists(&mut tx, parent).await?;
        }
        ensure_name_is_free(&mut tx, &name, parent, None).await?;
        let folder = sqlx::query_as(
            "INSERT INTO folders (parent_id, name) VALUES (?, ?) RETURNING id, parent_id, name",
        )
        .bind(parent)
        .bind(&name)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(folder)
    }

    pub async fn change(
        &self,
        id: i64,
        name: Option<&str>,
        parent: Patch<i64>,
    ) -> Result<Folder, ApiError> {
        let name = name.map(checked_name).transpose()?;
        let mut tx = begin_writing(&self.db).await?;
        let mut folder = existing(&mut tx, id).await?;
        if let Patch::Set(parent) = parent {
            if let Some(parent) = parent {
                ensure_target_exists(&mut tx, parent).await?;
                ensure_is_outside(&mut tx, parent, id).await?;
            }
            folder.parent_id = parent;
        }
        if let Some(name) = name {
            folder.name = name;
        }
        ensure_name_is_free(&mut tx, &folder.name, folder.parent_id, Some(id)).await?;
        sqlx::query("UPDATE folders SET parent_id = ?, name = ? WHERE id = ?")
            .bind(folder.parent_id)
            .bind(&folder.name)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(folder)
    }
}

pub async fn begin_writing(db: &SqlitePool) -> Result<Transaction<'static, Sqlite>, sqlx::Error> {
    db.begin_with("BEGIN IMMEDIATE").await
}

pub async fn ensure_target_exists(conn: &mut SqliteConnection, id: i64) -> Result<(), ApiError> {
    match find(conn, id).await? {
        Some(_) => Ok(()),
        None => Err(ApiError::BadRequest(
            "the chosen folder isn't there any more".into(),
        )),
    }
}

fn checked_name(name: &str) -> Result<String, ApiError> {
    let name = name.trim();
    let refused = |why: &str| Err(ApiError::BadRequest(format!("a folder's name {why}")));
    if name.is_empty() {
        return refused("can't be empty");
    }
    if name.chars().count() > MAX_NAME {
        return refused(&format!("can be at most {MAX_NAME} characters"));
    }
    if name.contains('/') {
        return refused("can't have a / in it");
    }
    if name.contains(|c: char| c.is_control() || LINE_SEPARATORS.contains(&c)) {
        return refused("has to be on one line");
    }
    Ok(name.to_owned())
}

async fn find(conn: &mut SqliteConnection, id: i64) -> Result<Option<Folder>, sqlx::Error> {
    sqlx::query_as("SELECT id, parent_id, name FROM folders WHERE id = ?")
        .bind(id)
        .fetch_optional(conn)
        .await
}

async fn existing(conn: &mut SqliteConnection, id: i64) -> Result<Folder, ApiError> {
    find(conn, id)
        .await?
        .ok_or_else(|| ApiError::Missing("this folder isn't there any more".into()))
}

async fn inside(
    conn: &mut SqliteConnection,
    parent: Option<i64>,
) -> Result<Vec<Folder>, sqlx::Error> {
    sqlx::query_as("SELECT id, parent_id, name FROM folders WHERE parent_id IS ? ORDER BY id")
        .bind(parent)
        .fetch_all(conn)
        .await
}

async fn ensure_is_outside(
    conn: &mut SqliteConnection,
    target: i64,
    folder: i64,
) -> Result<(), ApiError> {
    let is_inside: bool = sqlx::query_scalar(
        "WITH RECURSIVE up(id) AS (
             SELECT ?1
             UNION
             SELECT folders.parent_id FROM folders JOIN up ON folders.id = up.id
         )
         SELECT EXISTS (SELECT 1 FROM up WHERE id = ?2)",
    )
    .bind(target)
    .bind(folder)
    .fetch_one(conn)
    .await?;
    if is_inside {
        return Err(ApiError::BadRequest(
            "a folder can't be moved into itself or into a folder inside it".into(),
        ));
    }
    Ok(())
}

async fn ensure_name_is_free(
    conn: &mut SqliteConnection,
    name: &str,
    parent: Option<i64>,
    except: Option<i64>,
) -> Result<(), ApiError> {
    let siblings = inside(conn, parent).await?;
    let taken = siblings
        .iter()
        .find(|sibling| Some(sibling.id) != except && same_name(&sibling.name, name));
    match taken {
        Some(taken) => Err(ApiError::Conflict(format!(
            "there's already a folder named “{}” there",
            taken.name
        ))),
        None => Ok(()),
    }
}

fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}
