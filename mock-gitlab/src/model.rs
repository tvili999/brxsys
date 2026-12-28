//! What the mock GitLab has. All of it is in memory.

use chrono::{DateTime, NaiveDate, SecondsFormat, Utc};
use serde_json::{Value, json};

pub type Time = DateTime<Utc>;

/// A time as GitLab writes it.
pub fn time(at: Time) -> String {
    at.to_rfc3339_opts(SecondsFormat::Millis, true)
}

pub struct Gitlab {
    pub users: Vec<User>,
    pub tokens: Vec<Token>,
}

pub struct User {
    pub id: u64,
    pub username: &'static str,
    pub name: &'static str,
    pub created_at: Time,
}

/// A personal access token.
pub struct Token {
    pub id: u64,
    pub value: &'static str,
    pub name: &'static str,
    pub user: u64,
    pub scopes: &'static [&'static str],
    pub created_at: Time,
    pub expires_at: NaiveDate,
    pub revoked: bool,
}

impl Token {
    pub fn expired(&self) -> bool {
        self.expires_at <= Utc::now().date_naive()
    }
}

impl Gitlab {
    /// A user that's known to exist.
    pub fn user(&self, id: u64) -> &User {
        self.users
            .iter()
            .find(|user| user.id == id)
            .expect("ids come from the data")
    }

    /// The user as they're shown in other things, e.g. a note's author. `url` is the mock's.
    pub fn user_json(&self, id: u64, url: &str) -> Value {
        let user = self.user(id);
        json!({
            "id": user.id,
            "username": user.username,
            "public_email": "",
            "name": user.name,
            "state": "active",
            "locked": false,
            "avatar_url": null,
            "web_url": format!("{url}/{}", user.username),
        })
    }
}
