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
