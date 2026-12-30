use aws_lc_rs::{
    rand::SystemRandom,
    rsa::{KeyPair, KeySize},
    signature::{KeyPair as _, RSA_PKCS1_SHA256},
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

    pub fn sign(&self, claims: &Value) -> String {
        let header = json!({ "alg": "RS256", "kid": self.id, "typ": "JWT" });
        let part = |value: &Value| URL_SAFE_NO_PAD.encode(value.to_string());
        let signed = format!("{}.{}", part(&header), part(claims));
        let mut signature = vec![0; self.published.public_modulus_len()];
        self.published
            .sign(
                &RSA_PKCS1_SHA256,
                &SystemRandom::new(),
                signed.as_bytes(),
                &mut signature,
            )
            .expect("failed to sign");
        format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature))
    }
}
