//! The review provider API over the samples.

use axum::{
    Json, Router,
    extract::Query,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use brxsys_review_provider_api::{
    Error, FILES_PATH, Files, PROVIDER_PATH, Provider, REVIEW_PATH, Review,
};
use serde::Deserialize;

use crate::{
    samples::{self, ADDRESS, HOST, Sample},
    user::User,
};

pub struct Refusal(StatusCode, Error);

impl Refusal {
    pub fn new(status: StatusCode, error: impl Into<String>) -> Self {
        let error = error.into();
        Self(
            status,
            Error {
                error,
                connect: None,
            },
        )
    }
}

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        (self.0, Json(self.1)).into_response()
    }
}

pub fn router() -> Router {
    Router::new()
        .route(PROVIDER_PATH, get(provider))
        .route(REVIEW_PATH, get(review))
        .route(FILES_PATH, get(files))
        .route("/api/health", get(StatusCode::OK))
}

async fn provider(_user: User) -> Json<Provider> {
    Json(Provider {
        name: "Example Git".into(),
        addresses: vec![ADDRESS.into()],
    })
}

#[derive(Deserialize)]
struct Asked {
    url: String,
}

async fn review(_user: User, Query(asked): Query<Asked>) -> Result<Json<Review>, Refusal> {
    Ok(Json(find(&asked.url)?.review()))
}

/// Samples have only their newest version, so that's what is answered whichever was asked for.
async fn files(_user: User, Query(asked): Query<Asked>) -> Result<Json<Files>, Refusal> {
    Ok(Json(find(&asked.url)?.files()))
}

/// The sample at the address.
fn find(url: &str) -> Result<Sample, Refusal> {
    let number = samples::number_in(url).ok_or_else(|| {
        let error = format!("That isn’t the address of a merge request at {HOST}.");
        Refusal::new(StatusCode::BAD_REQUEST, error)
    })?;
    samples::all()
        .into_iter()
        .find(|sample| sample.number == number)
        .ok_or_else(|| {
            let error = format!("{HOST} has no merge request !{number} that you can see.");
            Refusal::new(StatusCode::NOT_FOUND, error)
        })
}
