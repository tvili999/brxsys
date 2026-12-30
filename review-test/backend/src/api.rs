//! The review provider API over the samples, and the pretend account.

use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Json, Router,
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use brxsys_review_provider_api::{
    Error, FILES_PATH, Files, PROVIDER_PATH, Provider, REVIEW_PATH, Review,
};
use serde::{Deserialize, Serialize};

use crate::{
    projects,
    samples::{self, ADDRESS, Behaviour, HOST, Sample},
    user::User,
};

/// The users with a connected account.
type Accounts = Arc<Mutex<HashSet<i64>>>;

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
        .merge(projects::router())
        .route("/api/health", get(StatusCode::OK))
        .route("/api/samples", get(list))
        .route("/api/account", get(account).put(connect).delete(disconnect))
        .with_state(Accounts::default())
}

async fn provider(_user: User) -> Json<Provider> {
    Json(Provider {
        name: "Example Git".into(),
        addresses: vec![ADDRESS.into()],
        projects: true,
        discussions: false,
    })
}

#[derive(Deserialize)]
struct Asked {
    url: String,
}

async fn review(
    user: User,
    State(accounts): State<Accounts>,
    Query(asked): Query<Asked>,
) -> Result<Json<Review>, Refusal> {
    Ok(Json(find(user, &accounts, &asked.url).await?.review()))
}

/// Samples have only their newest version, so that's what is answered whichever was asked for.
async fn files(
    user: User,
    State(accounts): State<Accounts>,
    Query(asked): Query<Asked>,
) -> Result<Json<Files>, Refusal> {
    Ok(Json(find(user, &accounts, &asked.url).await?.files()))
}

/// The sample at the address, once it has behaved as it's made to.
async fn find(User(user): User, accounts: &Accounts, url: &str) -> Result<Sample, Refusal> {
    let number = samples::number_in(url).ok_or_else(|| {
        let error = format!("That isn’t the address of a merge request at {HOST}.");
        Refusal::new(StatusCode::BAD_REQUEST, error)
    })?;
    let sample = samples::all()
        .into_iter()
        .find(|sample| sample.number == number)
        .ok_or_else(|| {
            let error = format!("{HOST} has no merge request !{number} that you can see.");
            Refusal::new(StatusCode::NOT_FOUND, error)
        })?;
    match sample.behaviour {
        Behaviour::Normal => {}
        Behaviour::Slow => tokio::time::sleep(Duration::from_secs(5)).await,
        Behaviour::Down => {
            let error = format!("{HOST} doesn’t answer.");
            return Err(Refusal::new(StatusCode::BAD_GATEWAY, error));
        }
        Behaviour::NeedsAccount if !accounts.lock().unwrap().contains(&user) => {
            return Err(Refusal(
                StatusCode::FORBIDDEN,
                Error {
                    error: format!("Connect your account at {HOST} first."),
                    connect: Some("/connect".into()),
                    unsure: false,
                },
            ));
        }
        Behaviour::NeedsAccount => {}
    }
    Ok(sample)
}

#[derive(Serialize)]
struct Listed {
    address: String,
    about: &'static str,
}

/// For the package's own page.
async fn list() -> Json<Vec<Listed>> {
    let listed = |sample: Sample| Listed {
        address: sample.address(),
        about: sample.about,
    };
    Json(samples::all().into_iter().map(listed).collect())
}

#[derive(Serialize)]
struct Account {
    connected: bool,
}

async fn account(User(user): User, State(accounts): State<Accounts>) -> Json<Account> {
    let connected = accounts.lock().unwrap().contains(&user);
    Json(Account { connected })
}

async fn connect(User(user): User, State(accounts): State<Accounts>) -> StatusCode {
    accounts.lock().unwrap().insert(user);
    StatusCode::NO_CONTENT
}

async fn disconnect(User(user): User, State(accounts): State<Accounts>) -> StatusCode {
    accounts.lock().unwrap().remove(&user);
    StatusCode::NO_CONTENT
}
