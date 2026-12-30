//! What's answered when something can't be done, in the form of the provider API.

use axum::{
    Json,
    extract::{self, FromRequest, FromRequestParts, Request},
    http::{StatusCode, request::Parts},
    response::{IntoResponse, Response},
};
use brxsys_review_provider_api::Error;
use serde::de::DeserializeOwned;

#[derive(Debug)]
pub struct Refusal(StatusCode, Error);

impl Refusal {
    pub fn new(status: StatusCode, error: impl Into<String>) -> Self {
        let error = error.into();
        Self(
            status,
            Error {
                error,
                connect: None,
                unsure: false,
                outdated: false,
            },
        )
    }

    /// The user has to connect an account first, on the page at `connect`.
    pub fn connect(error: impl Into<String>, connect: String) -> Self {
        let mut refusal = Self::new(StatusCode::FORBIDDEN, error);
        refusal.1.connect = Some(connect);
        refusal
    }

    /// What was asked for may have been done anyway.
    pub fn unsure(mut self) -> Self {
        self.1.unsure = true;
        self
    }

    pub fn outdated() -> Self {
        let error = "There’s a newer version of this merge request, so nothing was done.";
        let mut refusal = Self::new(StatusCode::CONFLICT, error);
        refusal.1.outdated = true;
        refusal
    }

    pub fn bad_form() -> Self {
        let error = "The request isn’t in the form it should be.";
        Self::new(StatusCode::BAD_REQUEST, error)
    }

    pub fn no_server() -> Self {
        Self::new(StatusCode::NOT_FOUND, "This server isn’t set up any more.")
    }
}

/// A failure of the package itself: the user can't do anything about it, so the log has the details.
impl From<String> for Refusal {
    fn from(error: String) -> Self {
        tracing::error!(error, "failed");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Something went wrong in the GitLab package. Its log says what.",
        )
    }
}

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        (self.0, Json(self.1)).into_response()
    }
}

/// A JSON body. Unlike axum's own, its error doesn't quote what was sent, which can be a token.
pub struct Body<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for Body<T> {
    type Rejection = Refusal;

    async fn from_request(request: Request, state: &S) -> Result<Self, Refusal> {
        match Json::from_request(request, state).await {
            Ok(Json(body)) => Ok(Self(body)),
            Err(_) => Err(Refusal::bad_form()),
        }
    }
}

/// The path's parts. Unlike axum's own, its error is in the API's form.
pub struct Path<T>(pub T);

impl<T: DeserializeOwned + Send, S: Send + Sync> FromRequestParts<S> for Path<T> {
    type Rejection = Refusal;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Refusal> {
        let path = extract::Path::from_request_parts(parts, state).await;
        path.map(|extract::Path(path)| Self(path))
            .map_err(|_| Refusal::bad_form())
    }
}

/// The query. Unlike axum's own, its error is in the API's form.
pub struct Query<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequestParts<S> for Query<T> {
    type Rejection = Refusal;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Refusal> {
        let query = extract::Query::from_request_parts(parts, state).await;
        query
            .map(|extract::Query(query)| Self(query))
            .map_err(|_| Refusal::bad_form())
    }
}
