//! The packages with embedding models, found and called through the system (see
//! `brxsys-embedding-provider-api`).

use std::{env, time::Duration};

use brxsys_embedding_provider_api::{
    EMBED_PATH, EmbedRequest, EmbedResponse, ErrorBody, Kind, LABEL, MODELS_PATH, Model, ModelList,
    VERSION,
};
use futures_util::future::join_all;
use serde::{Deserialize, de::DeserializeOwned};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const LIST_TIMEOUT: Duration = Duration::from_secs(5);
/// Someone waits for it: without an answer by then, the search is only by words.
const QUERY_TIMEOUT: Duration = Duration::from_secs(5);
/// Loading a large model on a slow machine is part of it.
const PASSAGES_TIMEOUT: Duration = Duration::from_secs(180);

#[derive(Clone)]
pub struct Providers {
    /// The system's address without a trailing slash, and this package's token.
    system: Option<(String, String)>,
    http: reqwest::Client,
}

/// An installed provider, and its models or why it didn't say them.
pub struct Provider {
    /// The package's name.
    pub id: String,
    pub models: Result<Vec<Model>, String>,
}

#[derive(Deserialize)]
struct Package {
    name: String,
}

impl Providers {
    pub fn from_env() -> Self {
        let var = |name| env::var(name).ok().filter(|value| !value.is_empty());
        Self::new(var("BRXSYS_URL").zip(var("BRXSYS_TOKEN")))
    }

    /// `system` is its address and a token for it.
    pub fn new(system: Option<(String, String)>) -> Self {
        Self {
            system: system.map(|(url, token)| (url.trim_end_matches('/').to_owned(), token)),
            http: reqwest::Client::builder()
                .connect_timeout(CONNECT_TIMEOUT)
                .build()
                .expect("failed to build the HTTP client"),
        }
    }

    /// Every installed one, by name.
    pub async fn list(&self) -> Result<Vec<Provider>, String> {
        let request = self
            .request(
                reqwest::Method::GET,
                &format!("/api/packages?label={LABEL}={VERSION}"),
            )?
            .timeout(LIST_TIMEOUT);
        let mut packages: Vec<Package> = answer("the system", request).await?;
        packages.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(join_all(packages.into_iter().map(|Package { name }| async {
            Provider {
                models: self.models(&name).await,
                id: name,
            }
        }))
        .await)
    }

    async fn models(&self, provider: &str) -> Result<Vec<Model>, String> {
        let request = self
            .request(
                reqwest::Method::GET,
                &format!("/pkg/{provider}{MODELS_PATH}"),
            )?
            .timeout(LIST_TIMEOUT);
        let list: ModelList = answer(provider, request).await?;
        Ok(list.models)
    }

    /// The texts' vectors, each `dimensions` long.
    pub async fn embed(
        &self,
        provider: &str,
        model: &str,
        dimensions: usize,
        kind: Kind,
        texts: Vec<String>,
    ) -> Result<Vec<Vec<f32>>, String> {
        let count = texts.len();
        let request = self
            .request(
                reqwest::Method::POST,
                &format!("/pkg/{provider}{EMBED_PATH}"),
            )?
            .timeout(match kind {
                Kind::Query => QUERY_TIMEOUT,
                Kind::Passage => PASSAGES_TIMEOUT,
            })
            .json(&EmbedRequest {
                model: model.into(),
                kind,
                texts,
            });
        let EmbedResponse { vectors, .. } = answer(provider, request).await?;
        let right = vectors.len() == count
            && vectors.iter().all(|vector| {
                vector.len() == dimensions && vector.iter().all(|value| value.is_finite())
            });
        if !right {
            return Err(format!("{provider} answered with wrong vectors"));
        }
        Ok(vectors)
    }

    fn request(
        &self,
        method: reqwest::Method,
        path: &str,
    ) -> Result<reqwest::RequestBuilder, String> {
        let (url, token) = self
            .system
            .as_ref()
            .ok_or("the wiki isn't connected to a system")?;
        Ok(self
            .http
            .request(method, format!("{url}{path}"))
            .bearer_auth(token))
    }
}

/// Sends a request, and reads the answer or why there's none, for people.
async fn answer<T: DeserializeOwned>(
    who: &str,
    request: reqwest::RequestBuilder,
) -> Result<T, String> {
    let failed = |err: reqwest::Error| {
        tracing::debug!(who, %err, "a call failed");
        if err.is_timeout() {
            format!("{who} didn't answer in time")
        } else {
            format!("{who} isn't answering")
        }
    };
    let response = request.send().await.map_err(failed)?;
    let status = response.status();
    if !status.is_success() {
        return Err(match response.json::<ErrorBody>().await {
            Ok(body) => format!("{who} says: {}", body.error),
            Err(_) => format!("{who} isn't answering ({status})"),
        });
    }
    response.json().await.map_err(failed)
}
