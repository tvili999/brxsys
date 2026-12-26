use serde::{Deserialize, Deserializer};

/// A nullable field of a PATCH body, telling a missing field (leave it) from `null` (clear it).
#[derive(Default)]
pub enum Patch<T> {
    #[default]
    Missing,
    Set(Option<T>),
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Patch<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // Only called when the field is present; a missing one takes the default.
        Option::deserialize(deserializer).map(Self::Set)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
    struct Body {
        #[serde(default)]
        parent: Patch<i64>,
    }

    fn parse(json: &str) -> Patch<i64> {
        serde_json::from_str::<Body>(json).unwrap().parent
    }

    #[test]
    fn tells_missing_from_null() {
        assert!(matches!(parse("{}"), Patch::Missing));
        assert!(matches!(parse(r#"{"parent":null}"#), Patch::Set(None)));
        assert!(matches!(parse(r#"{"parent":3}"#), Patch::Set(Some(3))));
    }
}
