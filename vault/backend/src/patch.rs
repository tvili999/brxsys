use serde::{Deserialize, Deserializer};

#[derive(Clone, Copy, Default)]
pub enum Patch<T> {
    #[default]
    Missing,
    Set(Option<T>),
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Patch<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Option::deserialize(deserializer).map(Self::Set)
    }
}
