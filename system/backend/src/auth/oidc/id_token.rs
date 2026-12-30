use jsonwebtoken::{
    Algorithm, DecodingKey, Header, Validation, decode, decode_header,
    jwk::{Jwk, JwkSet},
};
use serde::Deserialize;
use serde_json::Value;

const ASYMMETRIC: [Algorithm; 9] = [
    Algorithm::RS256,
    Algorithm::RS384,
    Algorithm::RS512,
    Algorithm::PS256,
    Algorithm::PS384,
    Algorithm::PS512,
    Algorithm::ES256,
    Algorithm::ES384,
    Algorithm::EdDSA,
];

#[derive(Deserialize)]
pub struct PublishedKeys {
    keys: Vec<Value>,
}

impl PublishedKeys {
    fn key_of(self, header: &Header) -> Option<Jwk> {
        let keys = self
            .keys
            .into_iter()
            .filter_map(|key| serde_json::from_value(key).ok())
            .collect();
        let mut set = JwkSet { keys };
        match &header.kid {
            Some(id) => set.find(id).cloned(),
            None if set.keys.len() == 1 => set.keys.pop(),
            None => None,
        }
    }
}

#[derive(Deserialize)]
pub struct Claims {
    pub sub: String,
    nonce: Option<String>,
    azp: Option<String>,
    pub preferred_username: Option<String>,
    pub name: Option<String>,
    pub groups: Option<Value>,
}

pub struct Expected<'a> {
    pub issuer: &'a str,
    pub client_id: &'a str,
    pub nonce: &'a str,
}

pub fn verify(id_token: &str, keys: PublishedKeys, expected: &Expected) -> Result<Claims, String> {
    let header = decode_header(id_token).map_err(|err| format!("ID token: {err}"))?;
    if !ASYMMETRIC.contains(&header.alg) {
        return Err(format!("ID token: {:?} isn't accepted", header.alg));
    }
    let key = keys
        .key_of(&header)
        .ok_or("ID token: its key isn't one of the provider's")?;
    let key = DecodingKey::from_jwk(&key).map_err(|err| format!("the provider's key: {err}"))?;

    let mut validation = Validation::new(header.alg);
    validation.set_issuer(&[expected.issuer]);
    validation.set_audience(&[expected.client_id]);
    validation.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
    let claims = decode::<Claims>(id_token, &key, &validation)
        .map_err(|err| format!("ID token: {err}"))?
        .claims;

    if claims.nonce.as_deref() != Some(expected.nonce) {
        return Err("ID token: it's from another login".into());
    }
    if claims
        .azp
        .as_deref()
        .is_some_and(|client| client != expected.client_id)
    {
        return Err("ID token: it's for another client".into());
    }
    if claims.sub.is_empty() {
        return Err("ID token: it names no account".into());
    }
    Ok(claims)
}

#[cfg(test)]
mod tests {
    use jsonwebtoken::{EncodingKey, encode, get_current_timestamp};
    use p256::{elliptic_curve::sec1::ToEncodedPoint, pkcs8::EncodePrivateKey};
    use serde_json::json;

    use super::*;

    struct Signer(p256::SecretKey);

    impl Signer {
        fn new() -> Self {
            Self(p256::SecretKey::from_slice(&[7; 32]).unwrap())
        }

        fn published(&self) -> Value {
            use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
            let point = self.0.public_key().to_encoded_point(false);
            json!({
                "kid": "ours",
                "kty": "EC",
                "crv": "P-256",
                "alg": "ES256",
                "x": URL_SAFE_NO_PAD.encode(point.x().unwrap()),
                "y": URL_SAFE_NO_PAD.encode(point.y().unwrap()),
            })
        }

        fn sign(&self, kid: Option<&str>, changed: Value) -> String {
            let key = EncodingKey::from_ec_der(self.0.to_pkcs8_der().unwrap().as_bytes());
            let mut header = Header::new(Algorithm::ES256);
            header.kid = kid.map(str::to_owned);
            encode(&header, &claims(changed), &key).unwrap()
        }
    }

    fn claims(changed: Value) -> Value {
        let mut claims = json!({
            "iss": "https://auth.example.com/",
            "aud": "brxsys",
            "sub": "someone",
            "exp": get_current_timestamp() + 60,
            "nonce": "a-nonce",
        });
        for (name, value) in changed.as_object().unwrap() {
            claims[name] = value.clone();
        }
        claims
    }

    fn check(id_token: &str, keys: Value) -> Result<Claims, String> {
        let expected = Expected {
            issuer: "https://auth.example.com/",
            client_id: "brxsys",
            nonce: "a-nonce",
        };
        let keys = serde_json::from_value(json!({ "keys": keys })).unwrap();
        verify(id_token, keys, &expected)
    }

    #[test]
    fn takes_a_token_signed_with_a_published_key() {
        let signer = Signer::new();
        let unknown_kind = json!({ "kid": "other", "kty": "FUTURE" });
        let several = json!([unknown_kind, signer.published()]);
        let claims = check(&signer.sign(Some("ours"), json!({})), several.clone()).unwrap();
        assert_eq!(claims.sub, "someone");
        for kid in [Some("other"), Some("missing"), None] {
            assert!(check(&signer.sign(kid, json!({})), several.clone()).is_err());
        }
    }

    #[test]
    fn a_token_that_names_no_key_is_checked_with_the_only_one() {
        let signer = Signer::new();
        let id_token = signer.sign(None, json!({}));
        assert!(check(&id_token, json!([signer.published()])).is_ok());
    }

    #[test]
    fn refuses_a_token_for_someone_else() {
        let signer = Signer::new();
        for changed in [
            json!({ "azp": "another-client" }),
            json!({ "aud": ["another-client"] }),
            json!({ "sub": "" }),
            json!({ "nonce": null }),
        ] {
            let id_token = signer.sign(Some("ours"), changed.clone());
            assert!(
                check(&id_token, json!([signer.published()])).is_err(),
                "{changed}"
            );
        }
        let for_several = signer.sign(None, json!({ "aud": ["other", "brxsys"], "azp": "brxsys" }));
        assert!(check(&for_several, json!([signer.published()])).is_ok());
    }

    #[test]
    fn refuses_a_symmetric_signature() {
        let secret = b"known to everyone";
        let key = EncodingKey::from_secret(secret);
        let id_token = encode(&Header::new(Algorithm::HS256), &claims(json!({})), &key).unwrap();
        let published = json!([{ "kty": "oct", "k": "a25vd24gdG8gZXZlcnlvbmU" }]);
        let problem = check(&id_token, published).err().unwrap();
        assert!(problem.contains("HS256 isn't accepted"), "{problem}");
    }
}
