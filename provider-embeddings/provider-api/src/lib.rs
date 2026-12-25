//! The brxsys embedding provider API: how packages turn texts into vectors, to search by meaning.
//! Callers and providers both depend on this crate. A provider is a package (or a dev tunnel) with
//! the label [`LABEL`] set to the API version it speaks, [`VERSION`]. It's called through the
//! system's proxy, at `/pkg/<provider>/` followed by the paths below.
//!
//! Version 1:
//! - `GET` [`MODELS_PATH`] returns a [`ModelList`]: the provider's name and the models that are
//!   ready. An empty list means it can't embed yet (e.g. no model was downloaded).
//! - `POST` [`EMBED_PATH`] takes an [`EmbedRequest`] and answers with an [`EmbedResponse`]: one
//!   normalized vector per text, in the same order.
//!
//! A request that can't be answered gets an HTTP error and an [`ErrorBody`],
//! `{ "error": "..." }`, with a message for people:
//! - `400`: a bad request, e.g. no texts, or more or longer ones than the limits below (`413` when
//!   the whole body is too big).
//! - `404`: the provider has no such model.
//! - `409`: the model isn't ready, or was removed while the request waited.
//! - `503`: too many requests are waiting. Try again later.
//! - `500`: the model couldn't be loaded or run.
//!
//! Vectors are normalized, so the dot product of two is their cosine similarity. Compare only
//! vectors of the same [`Model::id`]: it changes whenever the vectors would, so callers store
//! vectors by it.
//!
//! Embed what's searched for as [`Kind::Query`] and what's searched in as [`Kind::Passage`]. Some
//! models need the two marked differently, which is the provider's job: callers send plain texts.
//! Queries are answered before waiting passages.

use serde::{Deserialize, Serialize};

pub const LABEL: &str = "brxsys.embedding-provider";
pub const VERSION: &str = "1";
pub const MODELS_PATH: &str = "/embeddings/v1/models";
pub const EMBED_PATH: &str = "/embeddings/v1/embed";

/// The most texts in one [`EmbedRequest`].
pub const MAX_TEXTS: usize = 64;
/// The longest text of an [`EmbedRequest`], in bytes of UTF-8. Models read less than this: see
/// [`Model::max_tokens`].
pub const MAX_TEXT_BYTES: usize = 32 * 1024;

/// `GET /embeddings/v1/models`: what a provider can embed with now.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ModelList {
    /// The provider's name for people.
    pub name: String,
    pub models: Vec<Model>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Model {
    /// What the provider is asked for. Another file, quantization or pooling of the same model has
    /// another id, since its vectors differ.
    pub id: String,
    /// For people, e.g. "bge-m3".
    pub name: String,
    /// The length of its vectors.
    pub dimensions: usize,
    /// How many tokens of a text the model reads, its own special tokens and prefix included. The
    /// rest of a longer text doesn't count in its vector, so callers split long texts.
    pub max_tokens: usize,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// What someone searches for.
    Query,
    /// What's searched in.
    Passage,
}

/// `POST /embeddings/v1/embed`
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct EmbedRequest {
    /// The id of one of the provider's models.
    pub model: String,
    pub kind: Kind,
    /// 1 to [`MAX_TEXTS`] texts, each of at most [`MAX_TEXT_BYTES`].
    pub texts: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct EmbedResponse {
    /// The id of the model the vectors are from.
    pub model: String,
    /// One per text, in the request's order.
    pub vectors: Vec<Vec<f32>>,
}

/// The body of every HTTP error.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ErrorBody {
    pub error: String,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reads_and_writes_requests() {
        let body = json!({"model": "m", "kind": "query", "texts": ["a", "b"]});
        let request: EmbedRequest = serde_json::from_value(body.clone()).unwrap();
        assert_eq!(request.kind, Kind::Query);
        assert_eq!(serde_json::to_value(&request).unwrap(), body);
        assert_eq!(serde_json::to_value(Kind::Passage).unwrap(), "passage");
        let odd = json!({"model": "m", "kind": "document", "texts": []});
        assert!(serde_json::from_value::<EmbedRequest>(odd).is_err());
    }

    #[test]
    fn reads_lists_with_unknown_fields() {
        let list: ModelList = serde_json::from_value(json!({"name": "P", "models": [
            {"id": "a", "name": "A", "dimensions": 384, "max_tokens": 512, "later": true}
        ]}))
        .unwrap();
        assert_eq!(list.models[0].dimensions, 384);
    }
}
