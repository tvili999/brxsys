use sea_query::{Expr, ExprTrait, Func, Iden, OnConflict, Query};
use serde::Serialize;
use sqlx::{FromRow, SqliteExecutor, SqlitePool};

use crate::db::BuildSqlite;

#[derive(Iden)]
enum Users {
    Table,
    Id,
    Username,
    PasswordHash,
    HasPassword,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct User {
    pub id: i64,
    pub username: String,
    #[serde(skip)]
    pub password_hash: String,
    #[serde(skip)]
    pub has_password: bool,
}

const COLUMNS: [Users; 4] = [
    Users::Id,
    Users::Username,
    Users::PasswordHash,
    Users::HasPassword,
];

pub async fn find_by_username(
    db: &SqlitePool,
    username: &str,
) -> Result<Option<User>, sqlx::Error> {
    let (sql, values) = Query::select()
        .columns(COLUMNS)
        .from(Users::Table)
        .and_where(Expr::col(Users::Username).eq(username))
        .build_sqlite();
    sqlx::query_as_with(sql, values).fetch_optional(db).await
}

pub async fn find_by_id(db: impl SqliteExecutor<'_>, id: i64) -> Result<Option<User>, sqlx::Error> {
    let (sql, values) = Query::select()
        .columns(COLUMNS)
        .from(Users::Table)
        .and_where(Expr::col(Users::Id).eq(id))
        .build_sqlite();
    sqlx::query_as_with(sql, values).fetch_optional(db).await
}

/// Creates the user, or resets its password if the username already exists.
pub async fn upsert(
    db: &SqlitePool,
    username: &str,
    password_hash: &str,
) -> Result<(), sqlx::Error> {
    let (sql, values) = Query::insert()
        .into_table(Users::Table)
        .columns([Users::Username, Users::PasswordHash, Users::HasPassword])
        .values_panic([username.into(), password_hash.into(), true.into()])
        .on_conflict(
            OnConflict::column(Users::Username)
                .update_columns([Users::PasswordHash, Users::HasPassword])
                .to_owned(),
        )
        .build_sqlite();
    sqlx::query_with(sql, values).execute(db).await?;
    Ok(())
}

pub async fn is_taken(db: impl SqliteExecutor<'_>, username: &str) -> Result<bool, sqlx::Error> {
    let (sql, values) = Query::select()
        .column(Users::Id)
        .from(Users::Table)
        .and_where(
            Expr::expr(Func::lower(Expr::col(Users::Username)))
                .eq(Func::lower(Expr::val(username))),
        )
        .build_sqlite();
    let found: Option<i64> = sqlx::query_scalar_with(sql, values)
        .fetch_optional(db)
        .await?;
    Ok(found.is_some())
}

pub async fn insert_without_password(
    db: impl SqliteExecutor<'_>,
    username: &str,
    hash_of_nothing_known: &str,
) -> Result<User, sqlx::Error> {
    let (sql, values) = Query::insert()
        .into_table(Users::Table)
        .columns([Users::Username, Users::PasswordHash, Users::HasPassword])
        .values_panic([username.into(), hash_of_nothing_known.into(), false.into()])
        .returning(Query::returning().columns(COLUMNS))
        .build_sqlite();
    sqlx::query_as_with(sql, values).fetch_one(db).await
}
