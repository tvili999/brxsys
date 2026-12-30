use sea_query::{Expr, ExprTrait, Iden, Query};
use sqlx::{FromRow, SqliteExecutor};

use crate::db::BuildSqlite;

#[derive(Iden)]
enum ConnectedAccounts {
    Table,
    UserId,
    Issuer,
    Subject,
    Name,
    ConnectedAt,
}

#[derive(FromRow)]
pub struct ConnectedAccount {
    pub name: String,
    pub connected_at: String,
}

pub struct NewAccount<'a> {
    pub user_id: i64,
    pub issuer: &'a str,
    pub subject: &'a str,
    pub name: &'a str,
}

pub async fn user_of(
    db: impl SqliteExecutor<'_>,
    issuer: &str,
    subject: &str,
) -> Result<Option<i64>, sqlx::Error> {
    let (sql, values) = Query::select()
        .column(ConnectedAccounts::UserId)
        .from(ConnectedAccounts::Table)
        .and_where(Expr::col(ConnectedAccounts::Issuer).eq(issuer))
        .and_where(Expr::col(ConnectedAccounts::Subject).eq(subject))
        .build_sqlite();
    sqlx::query_scalar_with(sql, values)
        .fetch_optional(db)
        .await
}

pub async fn of_user(
    db: impl SqliteExecutor<'_>,
    issuer: &str,
    user_id: i64,
) -> Result<Option<ConnectedAccount>, sqlx::Error> {
    let (sql, values) = Query::select()
        .columns([ConnectedAccounts::Name, ConnectedAccounts::ConnectedAt])
        .from(ConnectedAccounts::Table)
        .and_where(Expr::col(ConnectedAccounts::Issuer).eq(issuer))
        .and_where(Expr::col(ConnectedAccounts::UserId).eq(user_id))
        .build_sqlite();
    sqlx::query_as_with(sql, values).fetch_optional(db).await
}

pub async fn insert(
    db: impl SqliteExecutor<'_>,
    account: NewAccount<'_>,
) -> Result<(), sqlx::Error> {
    let (sql, values) = Query::insert()
        .into_table(ConnectedAccounts::Table)
        .columns([
            ConnectedAccounts::UserId,
            ConnectedAccounts::Issuer,
            ConnectedAccounts::Subject,
            ConnectedAccounts::Name,
        ])
        .values_panic([
            account.user_id.into(),
            account.issuer.into(),
            account.subject.into(),
            account.name.into(),
        ])
        .build_sqlite();
    sqlx::query_with(sql, values).execute(db).await?;
    Ok(())
}
