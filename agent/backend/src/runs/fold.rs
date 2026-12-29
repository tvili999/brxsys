//! Preparing to fold finished work (see `folds.rs`), in sessions that work in branches. What was said and
//! done since a starting point is the session's open work (`open_from`, its first message). It starts right
//! before a user's message (see `sessions::start_turn`), and goes on until it's forgotten.

use crate::error::ApiError;

/// Forgets the session's open work: what's said next starts it anew.
pub async fn forget(conn: &mut sqlx::SqliteConnection, session: i64) -> Result<(), ApiError> {
    sqlx::query("UPDATE sessions SET open_from = NULL WHERE id = ?")
        .bind(session)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests;
