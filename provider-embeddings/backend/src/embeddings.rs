//! The embedding provider API (see `brxsys-embedding-provider-api`), for other packages.

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State, rejection::JsonRejection},
    http::StatusCode,
    routing::{get, post},
};
use brxsys_embedding_provider_api::{
    EMBED_PATH, EmbedRequest, EmbedResponse, MAX_TEXT_BYTES, MAX_TEXTS, MODELS_PATH, Model,
    ModelList,
};

use crate::{AppState, error::Refused, worker::Failure};

/// Room for the most and longest texts, also when JSON escapes many of their characters.
const MAX_BODY_BYTES: usize = 3 * MAX_TEXTS * MAX_TEXT_BYTES;

pub fn router() -> Router<AppState> {
    Router::new().route(MODELS_PATH, get(models)).route(
        EMBED_PATH,
        post(embed).layer(DefaultBodyLimit::max(MAX_BODY_BYTES)),
    )
}

async fn models(State(state): State<AppState>) -> Json<ModelList> {
    let store = &state.store;
    Json(ModelList {
        name: "Embedding models".into(),
        models: store
            .specs()
            .iter()
            .filter(|spec| store.is_ready(spec))
            .map(|spec| Model {
                id: spec.id.into(),
                name: spec.name.into(),
                dimensions: spec.dimensions,
                max_tokens: spec.max_tokens,
            })
            .collect(),
    })
}

async fn embed(
    State(state): State<AppState>,
    request: Result<Json<EmbedRequest>, JsonRejection>,
) -> Result<Json<EmbedResponse>, Refused> {
    let Json(request) = request.map_err(|err| {
        let status = match err.status() {
            StatusCode::PAYLOAD_TOO_LARGE => StatusCode::PAYLOAD_TOO_LARGE,
            _ => StatusCode::BAD_REQUEST,
        };
        Refused(status, err.body_text())
    })?;
    check(&request.texts).map_err(|message| Refused(StatusCode::BAD_REQUEST, message))?;
    let spec = state.store.find(&request.model).ok_or_else(|| {
        Refused(
            StatusCode::NOT_FOUND,
            format!("unknown model {:?}", request.model),
        )
    })?;
    if !state.store.is_ready(spec) {
        return Err(refuse(spec.name, Failure::NotReady));
    }
    let vectors = state
        .worker
        .embed(spec, request.kind, request.texts)
        .await
        .map_err(|failure| refuse(spec.name, failure))?;
    Ok(Json(EmbedResponse {
        model: spec.id.into(),
        vectors,
    }))
}

fn check(texts: &[String]) -> Result<(), String> {
    if texts.is_empty() {
        return Err("no texts to embed".into());
    }
    if texts.len() > MAX_TEXTS {
        return Err(format!(
            "{} texts are too many: at most {MAX_TEXTS} fit in a request",
            texts.len()
        ));
    }
    match texts.iter().position(|text| text.len() > MAX_TEXT_BYTES) {
        Some(index) => Err(format!(
            "text {index} is too long: {} bytes, of at most {MAX_TEXT_BYTES}",
            texts[index].len()
        )),
        None => Ok(()),
    }
}

fn refuse(model: &str, failure: Failure) -> Refused {
    match failure {
        Failure::Busy => Refused(
            StatusCode::SERVICE_UNAVAILABLE,
            "too many requests are waiting, try again later".into(),
        ),
        Failure::NotReady => Refused(
            StatusCode::CONFLICT,
            format!("{model} isn't downloaded: get it in the settings of the embedding provider"),
        ),
        Failure::Broken(error) => Refused(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("{model} couldn't run: {error}"),
        ),
    }
}
