use serde::Serialize;
use sha2::{Digest, Sha256};

#[derive(Debug, PartialEq, Serialize)]
pub struct Person {
    pub username: &'static str,
    pub name: &'static str,
    pub email: &'static str,
    pub groups: &'static [&'static str],
}

pub const PEOPLE: [Person; 6] = [
    Person {
        username: "alice",
        name: "Alice Archer",
        email: "alice@example.com",
        groups: &["brx"],
    },
    Person {
        username: "ben",
        name: "Ben Baker",
        email: "ben@example.com",
        groups: &["staff", "brx"],
    },
    Person {
        username: "cara",
        name: "Cara Cooper, outside the group",
        email: "cara@example.com",
        groups: &["staff"],
    },
    Person {
        username: "admin",
        name: "Someone called admin",
        email: "admin@example.com",
        groups: &["brx"],
    },
    Person {
        username: "12345",
        name: "Only Digits",
        email: "digits@example.com",
        groups: &["brx"],
    },
    Person {
        username: "zoé.őri",
        name: "Zoé Őri",
        email: "zoe@example.com",
        groups: &["brx"],
    },
];

impl Person {
    pub fn find(username: &str) -> Option<&'static Self> {
        PEOPLE.iter().find(|person| person.username == username)
    }

    pub fn sub(&self) -> String {
        format!(
            "{:x}",
            Sha256::digest(format!("mock-idp {}", self.username))
        )
    }
}
