//! Who is calling, by their personal access token.

use axum::{
    extract::{FromRequestParts, Query},
    http::{HeaderMap, Uri, header, request::Parts},
};

use crate::{
    Shared,
    error::{ApiError, ApiResult},
    model::{Gitlab, Token},
};

/// The scopes that let a token write, read, and read the user it belongs to.
const WRITE: &[&str] = &["api"];
const READ: &[&str] = &["api", "read_api"];
const READ_USER: &[&str] = &["api", "read_api", "read_user"];

/// The token a request came with, from the places GitLab takes one from.
pub fn sent_token(headers: &HeaderMap, uri: &Uri) -> Option<String> {
    let header = |name| headers.get(name).and_then(|value| value.to_str().ok());
    if let Some(token) = header("private-token") {
        return Some(token.to_owned());
    }
    if let Some(value) = header(header::AUTHORIZATION.as_str())
        && let Some((scheme, token)) = value.split_once(' ')
        && scheme.eq_ignore_ascii_case("bearer")
    {
        return Some(token.trim().to_owned());
    }
    let Query(query) = Query::<Vec<(String, String)>>::try_from_uri(uri).ok()?;
    query
        .into_iter()
        .find(|(name, _)| name == "private_token")
        .map(|(_, token)| token)
}

pub fn find_token<'a>(gitlab: &'a Gitlab, value: &str) -> Option<&'a Token> {
    gitlab.tokens.iter().find(|token| token.value == value)
}

/// A caller with a good token, or without any. A bad one is refused before the handler runs.
pub struct Caller(Option<CallerToken>);

pub struct CallerToken {
    pub id: u64,
    pub user: u64,
    scopes: &'static [&'static str],
}

impl Caller {
    fn with_scope(&self, scopes: &[&str]) -> ApiResult<Option<u64>> {
        match &self.0 {
            None => Ok(None),
            Some(token) if token.scopes.iter().any(|scope| scopes.contains(scope)) => {
                Ok(Some(token.user))
            }
            Some(_) => Err(ApiError::insufficient_scope(scopes)),
        }
    }

    /// Who reads, or `None` without a token: public projects can be read by anyone.
    pub fn reader(&self) -> ApiResult<Option<u64>> {
        self.with_scope(READ)
    }

    /// Who writes: never without a token.
    pub fn writer(&self) -> ApiResult<u64> {
        self.with_scope(WRITE)?.ok_or_else(ApiError::unauthorized)
    }

    /// The caller's own token, whatever it may do.
    pub fn token(&self) -> ApiResult<&CallerToken> {
        self.0.as_ref().ok_or_else(ApiError::unauthorized)
    }

    /// The user, for what a token that only reads the user is enough for.
    pub fn itself(&self) -> ApiResult<u64> {
        self.with_scope(READ_USER)?
            .ok_or_else(ApiError::unauthorized)
    }
}

impl FromRequestParts<Shared> for Caller {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, mock: &Shared) -> Result<Self, ApiError> {
        let Some(value) = sent_token(&parts.headers, &parts.uri) else {
            return Ok(Self(None));
        };
        let gitlab = mock.gitlab();
        let token = find_token(&gitlab, &value).ok_or_else(ApiError::unauthorized)?;
        if token.revoked {
            return Err(ApiError::revoked());
        }
        if token.expired() {
            return Err(ApiError::expired());
        }
        Ok(Self(Some(CallerToken {
            id: token.id,
            user: token.user,
            scopes: token.scopes,
        })))
    }
}
