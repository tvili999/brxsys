use aws_lc_rs::{
    rsa::{KeyPair, KeySize},
    signature::KeyPair as _,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub struct Keys {
    published: KeyPair,
    id: String,
}

impl Keys {
    pub fn generate() -> Self {
        let published = KeyPair::generate(KeySize::Rsa2048).expect("failed to make a key");
        let id = format!("{:x}", Sha256::digest(published.public_key()));
        Self { published, id }
    }

    pub fn published(&self) -> Value {
        let key = self.published.public_key();
        let encoded = |number: &[u8]| URL_SAFE_NO_PAD.encode(number);
        json!({
            "keys": [{
                "kid": self.id,
                "kty": "RSA",
                "use": "sig",
                "alg": "RS256",
                "n": encoded(key.modulus().big_endian_without_leading_zero()),
                "e": encoded(key.exponent().big_endian_without_leading_zero()),
            }]
        })
    }
}
