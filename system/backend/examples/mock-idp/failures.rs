use std::{collections::BTreeSet, sync::Arc, time::Duration};

use axum::{
    extract::{Request, State},
    http::StatusCode,
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Idp, claims::TOKEN_SECONDS, random_text};

const LATE_BY: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    NoAnswer,
    LateAnswer,
    ServerError,
    InvalidGrant,
    WrongNonce,
    WrongSignature,
    WrongIssuer,
    WrongAudience,
    ExpiredToken,
    MissingGroups,
}

impl Failure {
    pub const ALL: [Self; 10] = [
        Self::NoAnswer,
        Self::LateAnswer,
        Self::ServerError,
        Self::InvalidGrant,
        Self::WrongNonce,
        Self::WrongSignature,
        Self::WrongIssuer,
        Self::WrongAudience,
        Self::ExpiredToken,
        Self::MissingGroups,
    ];
}

pub type Failures = BTreeSet<Failure>;

pub async fn fail_to_answer(State(idp): State<Arc<Idp>>, request: Request, next: Next) -> Response {
    let failures = idp.failures.lock().unwrap().clone();
    if failures.contains(&Failure::NoAnswer) {
        return std::future::pending().await;
    }
    let answer = if failures.contains(&Failure::ServerError) {
        (StatusCode::INTERNAL_SERVER_ERROR, "Internal Server Error").into_response()
    } else {
        next.run(request).await
    };
    if failures.contains(&Failure::LateAnswer) {
        tokio::time::sleep(LATE_BY).await;
    }
    answer
}

pub fn spoil(claims: &mut Value, failures: &Failures) {
    if failures.contains(&Failure::WrongNonce) {
        claims["nonce"] = json!(random_text());
    }
    if failures.contains(&Failure::WrongIssuer) {
        claims["iss"] = json!("https://other-provider.example.com/");
    }
    if failures.contains(&Failure::WrongAudience) {
        claims["aud"] = json!("another-client");
    }
    if failures.contains(&Failure::ExpiredToken) {
        for time in ["exp", "iat", "auth_time"] {
            claims[time] = json!(claims[time].as_u64().unwrap_or_default() - 2 * TOKEN_SECONDS);
        }
    }
    if failures.contains(&Failure::MissingGroups) {
        claims.as_object_mut().unwrap().remove("groups");
    }
}
