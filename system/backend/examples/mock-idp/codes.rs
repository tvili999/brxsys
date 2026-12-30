use std::collections::HashMap;

use crate::{people::Person, random_text};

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
}

fn is_expired(login: &Login, now: u64) -> bool {
    now >= login.at + CODE_SECONDS
}
