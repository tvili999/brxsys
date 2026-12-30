use axum::http::StatusCode;
use serde::Serialize;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderFailure {
    Unreachable,
    InvalidAnswer,
}

impl ProviderFailure {
    pub fn status(self) -> StatusCode {
        match self {
            Self::Unreachable => StatusCode::SERVICE_UNAVAILABLE,
            Self::InvalidAnswer => StatusCode::FORBIDDEN,
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::Unreachable => "the identity provider can't be reached",
            Self::InvalidAnswer => "the identity provider gave an answer that isn't valid",
        }
    }
}
