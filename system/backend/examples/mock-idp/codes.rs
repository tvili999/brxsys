use std::collections::HashMap;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};

use super::{people::Person, random_text};

const CODE_SECONDS: u64 = 60;

pub struct Login {
    pub person: &'static Person,
    pub at: u64,
    pub return_address: String,
    pub scopes: Vec<&'static str>,
    pub nonce: Option<String>,
    pub code_challenge: Option<String>,
}

#[derive(Default)]
pub struct Codes(HashMap<String, Login>);

impl Codes {
    pub fn issue(&mut self, login: Login) -> String {
        self.0.retain(|_, it| !is_expired(it, login.at));
        let code = random_text();
        self.0.insert(code.clone(), login);
        code
    }

    pub fn redeem(
        &mut self,
        code: &str,
        return_address: &str,
        verifier: Option<&str>,
        now: u64,
    ) -> Option<Login> {
        let login = self.0.get(code)?;
        let challenge = verifier.map(challenge_of);
        if is_expired(login, now)
            || login.return_address != return_address
            || login.code_challenge != challenge
        {
            return None;
        }
        self.0.remove(code)
    }
}

fn is_expired(login: &Login, now: u64) -> bool {
    now >= login.at + CODE_SECONDS
}

pub fn challenge_of(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier))
}
