use crate::repository::Person;

fn person(name: &str, email: &str) -> Person {
    Person {
        name: name.to_owned(),
        email: email.to_owned(),
    }
}

pub fn anna() -> Person {
    person("Anna Example", "anna@example.com")
}

pub fn ben() -> Person {
    person("Ben Example", "ben@example.com")
}

pub fn dora_without_an_account() -> Person {
    person("Dóra Outsider", "dora@example.net")
}

pub fn dependency_bot() -> Person {
    person("dependency-bot", "bot@example.org")
}
