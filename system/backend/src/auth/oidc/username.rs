use sqlx::SqliteConnection;

use crate::users;

const FALLBACK: &str = "user";
const MAX_LEN: usize = 64;

pub async fn free_username(
    db: &mut SqliteConnection,
    name_at_provider: &str,
) -> Result<String, sqlx::Error> {
    let name = cleaned(name_at_provider);
    let mut candidate = name.clone();
    let mut number = 2;
    while users::is_taken(&mut *db, &candidate).await? {
        candidate = format!("{name}-{number}");
        number += 1;
    }
    Ok(candidate)
}

fn cleaned(name_at_provider: &str) -> String {
    let name: String = name_at_provider
        .trim()
        .chars()
        .take(MAX_LEN)
        .map(|c| match c {
            c if c.is_ascii_alphanumeric() || ".-_@".contains(c) => c,
            _ => '-',
        })
        .collect();
    if !name.contains(|c: char| c.is_ascii_alphanumeric()) {
        return FALLBACK.into();
    }
    if would_be_read_as_an_id(&name) {
        return format!("{FALLBACK}-{name}");
    }
    name
}

fn would_be_read_as_an_id(name: &str) -> bool {
    let digits = name.strip_prefix('-').unwrap_or(name);
    digits.bytes().all(|byte| byte.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    #[test]
    fn keeps_only_what_a_header_can_carry() {
        for (at_provider, expected) in [
            ("anna", "anna"),
            ("Anna.Smith_1@example.com", "Anna.Smith_1@example.com"),
            ("zoé.őri", "zo-.-ri"),
            ("anna smith\r\nx: y", "anna-smith--x--y"),
            ("山田", "user"),
            ("", "user"),
        ] {
            assert_eq!(cleaned(at_provider), expected);
        }
        assert_eq!(cleaned(&"a".repeat(1000)).len(), MAX_LEN);
    }

    #[test]
    fn a_name_is_never_read_as_an_id() {
        assert_eq!(cleaned("12345"), "user-12345");
        assert_eq!(cleaned("-7"), "user--7");
        assert_eq!(cleaned("7up"), "7up");
    }

    #[tokio::test]
    async fn a_taken_name_gets_a_number() {
        let dir = tempfile::tempdir().unwrap();
        let db = db::connect(&dir.path().join("system.db")).await.unwrap();
        db::migrate(&db).await.unwrap();
        for taken in ["anna", "Anna-2", "12345"] {
            users::upsert(&db, taken, "hash").await.unwrap();
        }
        let mut db = db.acquire().await.unwrap();
        for (at_provider, expected) in [
            ("ben", "ben"),
            ("anna", "anna-3"),
            ("ANNA", "ANNA-3"),
            ("12345", "user-12345"),
        ] {
            let name = free_username(&mut db, at_provider).await.unwrap();
            assert_eq!(name, expected);
        }
    }
}
