use std::time::Duration;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use form_urlencoded::{Serializer, byte_serialize};
use reqwest::{RequestBuilder, Url, header::CONTENT_TYPE};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{
    failure::ProviderFailure,
    id_token::{self, Claims, Expected, PublishedKeys},
    pending::PendingLogin,
    settings::Settings,
};

pub const TIME_LIMIT: Duration = Duration::from_secs(10);
const SCOPES: [&str; 2] = ["openid", "profile"];
const SCOPE_OF_GROUPS_AT_SOME_PROVIDERS: &str = "groups";

pub struct Provider {
    pub settings: Settings,
    http: reqwest::Client,
}

#[derive(Deserialize)]
struct Discovery {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    jwks_uri: String,
    #[serde(default)]
    scopes_supported: Vec<String>,
}

#[derive(Deserialize)]
struct Tokens {
    id_token: String,
}

pub struct Identity {
    pub issuer: String,
    pub subject: String,
    pub name: String,
    pub is_in_group: Option<bool>,
}

impl Discovery {
    fn scopes(&self) -> String {
        let groups = self
            .scopes_supported
            .iter()
            .map(String::as_str)
            .filter(|scope| *scope == SCOPE_OF_GROUPS_AT_SOME_PROVIDERS);
        SCOPES
            .into_iter()
            .chain(groups)
            .collect::<Vec<_>>()
            .join(" ")
    }
}

impl Provider {
    pub fn new(settings: Settings, time_limit: Duration) -> Result<Self, reqwest::Error> {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let http = reqwest::Client::builder()
            .timeout(time_limit)
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self { settings, http })
    }

    pub async fn begin(
        &self,
        return_address: String,
        connects_user: Option<i64>,
    ) -> Result<(Url, PendingLogin), ProviderFailure> {
        let discovery = self.discover().await?;
        let mut login_page = web_address(&discovery.authorization_endpoint)?;
        let pending = PendingLogin {
            state: random_text(),
            nonce: random_text(),
            verifier: random_text(),
            return_address,
            issuer: self.settings.issuer.clone(),
            token_endpoint: web_address(&discovery.token_endpoint)?.into(),
            jwks_uri: web_address(&discovery.jwks_uri)?.into(),
            connects_user,
        };
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(&pending.verifier));
        login_page.query_pairs_mut().extend_pairs([
            ("response_type", "code"),
            ("client_id", &self.settings.client_id),
            ("redirect_uri", &pending.return_address),
            ("scope", &discovery.scopes()),
            ("state", &pending.state),
            ("nonce", &pending.nonce),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
        ]);
        Ok((login_page, pending))
    }

    pub async fn finish(
        &self,
        pending: &PendingLogin,
        code: &str,
    ) -> Result<Identity, ProviderFailure> {
        let form = Serializer::new(String::new())
            .extend_pairs([
                ("grant_type", "authorization_code"),
                ("code", code),
                ("redirect_uri", &pending.return_address),
                ("code_verifier", &pending.verifier),
            ])
            .finish();
        let exchange = self
            .http
            .post(&pending.token_endpoint)
            .basic_auth(
                encoded(&self.settings.client_id),
                Some(encoded(&self.settings.client_secret)),
            )
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(form);
        let keys = self.http.get(&pending.jwks_uri);
        let (tokens, keys) = tokio::try_join!(
            answer::<Tokens>("token", exchange),
            answer::<PublishedKeys>("keys", keys),
        )?;
        let expected = Expected {
            issuer: &self.settings.issuer,
            client_id: &self.settings.client_id,
            nonce: &pending.nonce,
        };
        let claims = id_token::verify(&tokens.id_token, keys, &expected).map_err(invalid)?;
        Ok(self.identity(claims))
    }

    fn identity(&self, claims: Claims) -> Identity {
        let Settings { issuer, group, .. } = &self.settings;
        if group.is_some() && claims.groups.is_none() {
            tracing::warn!("the ID token has no groups: the provider has to send them");
        }
        let groups = claims.groups.as_ref().and_then(Value::as_array);
        let is_in_group = group.as_ref().map(|group| {
            groups.is_some_and(|groups| groups.iter().any(|it| it.as_str() == Some(group)))
        });
        let name = [claims.preferred_username, claims.name]
            .into_iter()
            .flatten()
            .find(|name| !name.trim().is_empty())
            .unwrap_or_else(|| claims.sub.clone());
        Identity {
            issuer: issuer.clone(),
            subject: claims.sub,
            name,
            is_in_group,
        }
    }

    async fn discover(&self) -> Result<Discovery, ProviderFailure> {
        let issuer = &self.settings.issuer;
        let address = format!(
            "{}/.well-known/openid-configuration",
            issuer.trim_end_matches('/')
        );
        let discovery: Discovery = answer("discovery", self.http.get(address)).await?;
        if discovery.issuer != *issuer {
            return Err(invalid(format!(
                "OIDC_ISSUER is {issuer}, but the provider says that it's {}",
                discovery.issuer
            )));
        }
        Ok(discovery)
    }
}

async fn answer<T: DeserializeOwned>(
    request_name: &str,
    request: RequestBuilder,
) -> Result<T, ProviderFailure> {
    let unreachable = |err: reqwest::Error| {
        tracing::warn!(?err, request_name, "the identity provider didn't answer");
        ProviderFailure::Unreachable
    };
    let response = request.send().await.map_err(unreachable)?;
    let status = response.status();
    let body = response.bytes().await.map_err(unreachable)?;
    if status.is_server_error() {
        tracing::warn!(%status, request_name, "the identity provider has an error");
        return Err(ProviderFailure::Unreachable);
    }
    if !status.is_success() {
        let reason = error_code(&body);
        return Err(invalid(format!("{request_name}: {status} {reason}")));
    }
    serde_json::from_slice(&body).map_err(|err| {
        let place = (err.line(), err.column());
        invalid(format!(
            "{request_name}: not the expected JSON at {place:?}"
        ))
    })
}

fn error_code(body: &[u8]) -> String {
    #[derive(Deserialize)]
    struct Refusal {
        error: String,
    }
    serde_json::from_slice::<Refusal>(body)
        .map(|refusal| refusal.error.escape_debug().take(100).collect())
        .unwrap_or_default()
}

fn invalid(problem: impl std::fmt::Display) -> ProviderFailure {
    tracing::warn!(%problem, "the identity provider's answer isn't valid");
    ProviderFailure::InvalidAnswer
}

fn web_address(address: &str) -> Result<Url, ProviderFailure> {
    Url::parse(address)
        .ok()
        .filter(|url| matches!(url.scheme(), "http" | "https"))
        .ok_or_else(|| invalid(format!("{address} isn't a web address")))
}

fn encoded(text: &str) -> String {
    byte_serialize(text.as_bytes()).collect()
}

pub fn random_text() -> String {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).expect("failed to read OS randomness");
    URL_SAFE_NO_PAD.encode(bytes)
}
