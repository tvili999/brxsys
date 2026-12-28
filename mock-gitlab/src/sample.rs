//! The sample data the mock starts with. All of it is made up.

use chrono::{Duration, Utc};

use crate::model::{Gitlab, Time, Token, User};

const ANNA: u64 = 11;
const BEN: u64 = 12;
const CARA: u64 = 13;

/// So that the times look the same relative to today whenever it's started.
fn days_ago(days: i64) -> Time {
    Utc::now() - Duration::days(days)
}

pub fn gitlab() -> Gitlab {
    let user = |id, username, name| User {
        id,
        username,
        name,
        created_at: days_ago(400),
    };
    Gitlab {
        users: vec![
            user(ANNA, "anna", "Anna Example"),
            user(BEN, "ben", "Ben Example"),
            user(CARA, "cara", "Cara Example"),
        ],
        tokens: tokens(),
    }
}

fn tokens() -> Vec<Token> {
    let token = |id, value, name, user, scopes, expires_in, revoked| Token {
        id,
        value,
        name,
        user,
        scopes,
        created_at: days_ago(60),
        expires_at: (Utc::now() + Duration::days(expires_in)).date_naive(),
        revoked,
    };
    vec![
        token(1, "mock-anna", "comments", ANNA, &["api"], 200, false),
        token(
            2,
            "mock-anna-read",
            "only reads",
            ANNA,
            &["read_api"],
            200,
            false,
        ),
        token(
            3,
            "mock-anna-user",
            "only the user",
            ANNA,
            &["read_user"],
            200,
            false,
        ),
        token(4, "mock-anna-expired", "expired", ANNA, &["api"], -3, false),
        token(5, "mock-anna-revoked", "revoked", ANNA, &["api"], 200, true),
        token(6, "mock-ben", "comments", BEN, &["api"], 30, false),
        token(7, "mock-cara", "comments", CARA, &["api"], 5, false),
    ]
}
