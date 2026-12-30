//! Personal API tokens: long-lived `bxu_` tokens a user creates for scripts, CLIs and the dev
//! client. A token acts as its user until revoked. Only its SHA-256 is stored, so the token is
//! shown once, when it's created.

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, get},
};
use sea_query::{Alias, Expr, ExprTrait, Iden, Order, Query};
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, SqlitePool};

use super::{
    AuthUser,
    opaque::{generate, hash},
};
use crate::{
    AppState,
    db::{BuildSqlite, utc},
    error::ApiError,
};

/// Tells the auth layer to look the token up here instead of verifying it as a JWT, and makes a
/// leaked token easy to spot.
pub const PREFIX: &str = "bxu_";
const HINT_LEN: usize = 4;
const MAX_NAME_LEN: usize = 64;

#[derive(Iden)]
enum ApiTokens {
    Table,
    Id,
    UserId,
    Name,
    TokenHash,
    Hint,
    CreatedAt,
    LastUsedAt,
}

#[derive(Iden)]
enum Users {
    Table,
    Id,
    Username,
}

#[derive(FromRow)]
struct TokenRow {
    id: i64,
    name: String,
    hint: String,
    created_at: String,
    last_used_at: Option<String>,
}

const COLUMNS: [ApiTokens; 5] = [
    ApiTokens::Id,
    ApiTokens::Name,
    ApiTokens::Hint,
    ApiTokens::CreatedAt,
    ApiTokens::LastUsedAt,
];

/// A token as the API lists it; never contains the token itself.
#[derive(Serialize)]
struct TokenView {
    id: i64,
    name: String,
    /// The token's last characters.
    hint: String,
    created_at: String,
    last_used_at: Option<String>,
}

impl From<TokenRow> for TokenView {
    fn from(row: TokenRow) -> Self {
        Self {
            id: row.id,
            name: row.name,
            hint: row.hint,
            created_at: utc(&row.created_at),
            last_used_at: row.last_used_at.as_deref().map(utc),
        }
    }
}

/// Resolves a `bxu_` token to its user, and records that it was used.
pub async fn authenticate(db: &SqlitePool, token: &str) -> Result<Option<AuthUser>, sqlx::Error> {
    let (sql, values) = Query::select()
        .column((ApiTokens::Table, ApiTokens::Id))
        .expr_as(Expr::col((Users::Table, Users::Id)), Alias::new("user_id"))
        .column((Users::Table, Users::Username))
        .from(ApiTokens::Table)
        .inner_join(
            Users::Table,
            Expr::col((Users::Table, Users::Id)).equals((ApiTokens::Table, ApiTokens::UserId)),
        )
        .and_where(Expr::col((ApiTokens::Table, ApiTokens::TokenHash)).eq(hash(token)))
        .build_sqlite();
    let Some((token_id, user_id, username)) =
        sqlx::query_as_with::<_, (i64, i64, String), _>(sql, values)
            .fetch_optional(db)
            .await?
    else {
        return Ok(None);
    };

    // At most once a minute, so a busy client doesn't turn every request into a write.
    let (sql, values) =
        Query::update()
            .table(ApiTokens::Table)
            .value(ApiTokens::LastUsedAt, Expr::current_timestamp())
            .and_where(Expr::col(ApiTokens::Id).eq(token_id))
            .and_where(Expr::col(ApiTokens::LastUsedAt).is_null().or(
                Expr::col(ApiTokens::LastUsedAt).lt(Expr::cust("datetime('now', '-1 minute')")),
            ))
            .build_sqlite();
    sqlx::query_with(sql, values).execute(db).await?;

    Ok(Some(AuthUser {
        id: user_id,
        username,
    }))
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(list).post(create))
        .route("/{id}", delete(revoke))
}

/// The caller's own tokens, newest first.
async fn list(
    user: AuthUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<TokenView>>, ApiError> {
    let (sql, values) = Query::select()
        .columns(COLUMNS)
        .from(ApiTokens::Table)
        .and_where(Expr::col(ApiTokens::UserId).eq(user.id))
        .order_by(ApiTokens::Id, Order::Desc)
        .build_sqlite();
    let rows: Vec<TokenRow> = sqlx::query_as_with(sql, values)
        .fetch_all(&state.db)
        .await?;
    Ok(Json(rows.into_iter().map(TokenView::from).collect()))
}

#[derive(Deserialize)]
struct CreateRequest {
    name: String,
}

#[derive(Serialize)]
pub(super) struct Created {
    #[serde(flatten)]
    view: TokenView,
    /// The token itself. This is the only time it's returned.
    pub(super) token: String,
}

async fn create(
    user: AuthUser,
    State(state): State<AppState>,
    Json(req): Json<CreateRequest>,
) -> Result<(StatusCode, Json<Created>), ApiError> {
    let name = req.name.trim();
    if name.is_empty() {
        return Err(ApiError::BadRequest("the token needs a name".into()));
    }
    if name.chars().count() > MAX_NAME_LEN {
        return Err(ApiError::BadRequest(format!(
            "the name can be at most {MAX_NAME_LEN} characters"
        )));
    }

    let created = issue(&state.db, user.id, name).await?;
    tracing::info!(user = user.id, token = created.view.id, "created API token");
    Ok((StatusCode::CREATED, Json(created)))
}

pub(super) async fn issue(
    db: &SqlitePool,
    user_id: i64,
    name: &str,
) -> Result<Created, sqlx::Error> {
    let token = generate(PREFIX);
    let hint = &token[token.len() - HINT_LEN..];
    let (sql, values) = Query::insert()
        .into_table(ApiTokens::Table)
        .columns([
            ApiTokens::UserId,
            ApiTokens::Name,
            ApiTokens::TokenHash,
            ApiTokens::Hint,
        ])
        .values_panic([
            user_id.into(),
            name.into(),
            hash(&token).into(),
            hint.into(),
        ])
        .returning(Query::returning().columns(COLUMNS))
        .build_sqlite();
    let row: TokenRow = sqlx::query_as_with(sql, values).fetch_one(db).await?;
    Ok(Created {
        view: row.into(),
        token,
    })
}

/// Deletes one of the caller's tokens; anything using it stops working right away.
async fn revoke(
    user: AuthUser,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let (sql, values) = Query::delete()
        .from_table(ApiTokens::Table)
        .and_where(Expr::col(ApiTokens::Id).eq(id))
        .and_where(Expr::col(ApiTokens::UserId).eq(user.id))
        .build_sqlite();
    let result = sqlx::query_with(sql, values).execute(&state.db).await?;
    if result.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    tracing::info!(user = user.id, token = id, "revoked API token");
    Ok(StatusCode::NO_CONTENT)
}
