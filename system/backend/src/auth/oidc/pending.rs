use std::time::Duration;

use axum::http::{HeaderMap, header::COOKIE};
use serde::{Deserialize, Serialize};

use super::super::Jwt;

pub const TIME_TO_LOG_IN: Duration = Duration::from_secs(10 * 60);
const AUDIENCE: &str = "oidc-login";
const COOKIE_NAME: &str = "brxsys-oidc";
const COOKIE_PATH: &str = "/api/auth/oidc";

#[derive(Deserialize, Serialize)]
pub struct PendingLogin {
    pub state: String,
    pub nonce: String,
    pub verifier: String,
    pub return_address: String,
    pub issuer: String,
    pub token_endpoint: String,
    pub jwks_uri: String,
    pub connects_user: Option<i64>,
}

impl PendingLogin {
    pub fn cookie(&self, jwt: &Jwt) -> Result<String, jsonwebtoken::errors::Error> {
        let sealed = jwt.seal(AUDIENCE, self, TIME_TO_LOG_IN)?;
        Ok(self.set_cookie(&sealed, TIME_TO_LOG_IN))
    }

    pub fn of_browser(headers: &HeaderMap, jwt: &Jwt) -> Option<Self> {
        headers
            .get_all(COOKIE)
            .iter()
            .filter_map(|cookies| cookies.to_str().ok())
            .flat_map(|cookies| cookies.split(';'))
            .filter_map(|cookie| cookie.trim().split_once('='))
            .filter(|(name, _)| *name == COOKIE_NAME)
            .find_map(|(_, sealed)| jwt.open(AUDIENCE, sealed))
    }

    pub fn removed_cookie(&self) -> String {
        self.set_cookie("", Duration::ZERO)
    }

    fn set_cookie(&self, value: &str, lifetime: Duration) -> String {
        let secure = match self.return_address.starts_with("https:") {
            true => "; Secure",
            false => "",
        };
        format!(
            "{COOKIE_NAME}={value}; HttpOnly; SameSite=Lax; Path={COOKIE_PATH}; Max-Age={}{secure}",
            lifetime.as_secs()
        )
    }
}
