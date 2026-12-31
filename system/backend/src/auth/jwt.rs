use std::time::Duration;

use jsonwebtoken::{
    Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, encode, get_current_timestamp,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::users::User;

const TOKEN_TTL: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// Package-scoped tokens are short-lived; the page refreshes its token through its parent frame.
pub const SCOPED_TOKEN_TTL: Duration = Duration::from_secs(15 * 60);
const SECRET_LEN: usize = 64;

#[derive(Debug, Serialize, Deserialize)]
pub struct Claims {
    /// User id. JWT requires `sub` to be a string.
    pub sub: String,
    pub username: String,
    /// Set on package-scoped tokens: the package the user is using.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pkg: Option<String>,
    pub iat: u64,
    pub exp: u64,
}

#[derive(Serialize)]
struct Sealed<'a, T> {
    aud: &'a str,
    exp: u64,
    #[serde(flatten)]
    content: &'a T,
}

#[derive(Deserialize)]
struct Opened<T> {
    #[serde(flatten)]
    content: T,
}

pub struct Jwt {
    encoding: EncodingKey,
    decoding: DecodingKey,
    validation: Validation,
}

impl Jwt {
    pub fn new(secret: &[u8]) -> Self {
        Self {
            encoding: EncodingKey::from_secret(secret),
            decoding: DecodingKey::from_secret(secret),
            validation: Validation::new(Algorithm::HS256),
        }
    }

    pub fn issue(&self, user: &User) -> Result<String, jsonwebtoken::errors::Error> {
        self.sign(user.id, &user.username, None, TOKEN_TTL)
    }

    /// A token for `user` inside `package`, e.g. for the package's page in an iframe.
    pub fn issue_scoped(
        &self,
        user_id: i64,
        username: &str,
        package: &str,
    ) -> Result<String, jsonwebtoken::errors::Error> {
        self.sign(user_id, username, Some(package), SCOPED_TOKEN_TTL)
    }

    fn sign(
        &self,
        user_id: i64,
        username: &str,
        package: Option<&str>,
        ttl: Duration,
    ) -> Result<String, jsonwebtoken::errors::Error> {
        let now = get_current_timestamp();
        let claims = Claims {
            sub: user_id.to_string(),
            username: username.to_owned(),
            pkg: package.map(str::to_owned),
            iat: now,
            exp: now + ttl.as_secs(),
        };
        encode(&Header::new(Algorithm::HS256), &claims, &self.encoding)
    }

    pub fn seal<T: Serialize>(
        &self,
        audience: &str,
        content: &T,
        lifetime: Duration,
    ) -> Result<String, jsonwebtoken::errors::Error> {
        let sealed = Sealed {
            aud: audience,
            exp: get_current_timestamp() + lifetime.as_secs(),
            content,
        };
        encode(&Header::new(Algorithm::HS256), &sealed, &self.encoding)
    }

    pub fn open<T: DeserializeOwned>(&self, audience: &str, sealed: &str) -> Option<T> {
        let mut validation = Validation::new(Algorithm::HS256);
        validation.set_audience(&[audience]);
        validation.set_required_spec_claims(&["aud", "exp"]);
        validation.leeway = 0;
        decode::<Opened<T>>(sealed, &self.decoding, &validation)
            .map(|data| data.claims.content)
            .ok()
    }

    pub fn verify(&self, token: &str) -> Option<Claims> {
        decode(token, &self.decoding, &self.validation)
            .map(|data| data.claims)
            .ok()
    }
}

pub fn generate_secret() -> Vec<u8> {
    let mut secret = vec![0; SECRET_LEN];
    getrandom::fill(&mut secret).expect("failed to read OS randomness");
    secret
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    const LIFETIME: Duration = Duration::from_secs(60);

    #[test]
    fn what_is_sealed_opens_only_for_its_audience() {
        let jwt = Jwt::new(b"test secret");
        let sealed = jwt.seal("a", &json!({ "key": "value" }), LIFETIME).unwrap();
        assert_eq!(jwt.open::<Value>("a", &sealed).unwrap()["key"], "value");
        assert!(jwt.open::<Value>("b", &sealed).is_none());
        assert!(Jwt::new(b"other").open::<Value>("a", &sealed).is_none());
    }

    #[test]
    fn what_is_sealed_runs_out() {
        let jwt = Jwt::new(b"test secret");
        let sealed_until = |exp| {
            let sealed = Sealed {
                aud: "a",
                exp,
                content: &json!({}),
            };
            encode(&Header::new(Algorithm::HS256), &sealed, &jwt.encoding).unwrap()
        };
        let now = get_current_timestamp();
        assert!(jwt.open::<Value>("a", &sealed_until(now + 60)).is_some());
        assert!(jwt.open::<Value>("a", &sealed_until(now - 1)).is_none());
    }

    #[test]
    fn a_login_token_and_something_sealed_never_pass_for_each_other() {
        let jwt = Jwt::new(b"test secret");
        let claims = json!({ "sub": "1", "username": "admin", "iat": 0 });
        let sealed = jwt.seal("a", &claims, LIFETIME).unwrap();
        assert!(jwt.verify(&sealed).is_none());

        let login = jwt.issue_scoped(1, "admin", "a").unwrap();
        assert!(jwt.verify(&login).is_some());
        assert!(jwt.open::<Value>("a", &login).is_none());
    }
}
