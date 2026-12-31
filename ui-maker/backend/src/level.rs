//! How capable a model a UI needs. The agent asks for a level and never for a model, so it doesn't have
//! to know the models.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(rename_all = "snake_case")]
pub enum Level {
    /// Quick, and good enough for most UIs.
    #[default]
    Fast,
    /// Slower and costlier, for a complex UI.
    Capable,
}

/// The model a level uses when the user chose none.
pub struct Preferred {
    pub id: &'static str,
    /// For people.
    pub name: &'static str,
}

impl Level {
    pub const ALL: [Self; 2] = [Self::Fast, Self::Capable];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fast => "fast",
            Self::Capable => "capable",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|level| level.as_str() == value)
    }

    pub fn preferred(self) -> Preferred {
        match self {
            Self::Fast => Preferred { id: "claude-sonnet-5-5", name: "Claude Sonnet 5.5" },
            Self::Capable => Preferred { id: "claude-opus-5-6", name: "Claude Opus 5.6" },
        }
    }
}
