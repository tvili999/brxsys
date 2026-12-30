use axum::http::StatusCode;
use serde::Serialize;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderFailure {
    Unreachable,
    InvalidAnswer,
    Expired,
    NotInGroup,
    NotConnected,
    AdminNotConnected,
    BelongsToAnotherUser,
    OtherAccountConnected,
}

impl ProviderFailure {
    pub fn status(self) -> StatusCode {
        match self {
            Self::Unreachable => StatusCode::SERVICE_UNAVAILABLE,
            Self::Expired => StatusCode::BAD_REQUEST,
            Self::InvalidAnswer
            | Self::NotInGroup
            | Self::NotConnected
            | Self::AdminNotConnected => StatusCode::FORBIDDEN,
            Self::BelongsToAnotherUser | Self::OtherAccountConnected => StatusCode::CONFLICT,
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::Unreachable => "the identity provider can't be reached",
            Self::InvalidAnswer => "the identity provider gave an answer that isn't valid",
            Self::Expired => "this login took too long, or was started in another browser",
            Self::NotInGroup => "the account isn't in the group that can use this system",
            Self::NotConnected => "the account isn't connected to a user",
            Self::AdminNotConnected => "the admin's account has to be connected first",
            Self::BelongsToAnotherUser => "the account is connected to another user",
            Self::OtherAccountConnected => "another account is connected already",
        }
    }
}
