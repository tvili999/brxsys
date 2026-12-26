//! The HTTP API under `/api`. Everything but `/health` needs a signed-in user or a package, and
//! every change a user. The package's README describes it.

use axum::{Json, Router, extract::DefaultBodyLimit, routing::get};
use serde::Serialize;

use crate::{AppState, comments, error::ApiError, events, files, pages, search, versions};

/// The largest JSON body: enough for the longest page, escaped.
const MAX_BODY: usize = 16 * 1024 * 1024;

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .merge(pages::router())
        .merge(versions::router())
        .merge(comments::router())
        .merge(files::router())
        .merge(search::router())
        .merge(events::router())
        // An unknown path would get the frontend's page otherwise, and a wrong method no body.
        .fallback(async || ApiError::NotFound)
        .method_not_allowed_fallback(async || ApiError::MethodNotAllowed)
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .with_state(state)
}

#[derive(Serialize)]
struct Health {
    status: &'static str,
    version: &'static str,
}

async fn health() -> Json<Health> {
    Json(Health {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
    })
}

#[cfg(test)]
mod tests;
