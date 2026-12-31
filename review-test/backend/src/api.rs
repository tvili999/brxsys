//! The review provider API over the samples, and the pretend account.

use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Json, Router,
    extract::{self, FromRequestParts, Path, State},
    http::{StatusCode, request::Parts},
    response::{IntoResponse, Response},
    routing::get,
};
use brxsys_review_provider_api::{
    COMMIT_FILES_PATH, COMMIT_PATH, COMMITS_PATH, Commit, Commits, Error, FILES_PATH, Files,
    PROVIDER_PATH, Provider, REVIEW_PATH, Review,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::{
    merging::{self, Changes},
    graph, projects, reviews,
    samples::{self, ADDRESS, Behaviour, HOST, Sample},
    user::User,
};

#[derive(Default)]
pub struct Memory {
    /// The users with a connected account.
    accounts: Mutex<HashSet<i64>>,
    pub changes: Mutex<Changes>,
}

pub type Shared = Arc<Memory>;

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

    pub fn outdated() -> Self {
        let error = "There’s a newer version, so nothing was done.";
        let mut refusal = Self::new(StatusCode::CONFLICT, error);
        refusal.1.outdated = true;
        refusal
    }
}

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        (self.0, Json(self.1)).into_response()
    }
}

/// The query. Unlike axum's own, its error is in the API's form.
pub struct Query<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequestParts<S> for Query<T> {
    type Rejection = Refusal;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Refusal> {
        let query = extract::Query::from_request_parts(parts, state).await;
        query.map(|extract::Query(query)| Self(query)).map_err(|_| {
            let error = "The request isn’t in the form it should be.";
            Refusal::new(StatusCode::BAD_REQUEST, error)
        })
    }
}

pub fn router() -> Router {
    Router::new()
        .route(PROVIDER_PATH, get(provider))
        .route(REVIEW_PATH, get(review))
        .route(FILES_PATH, get(files))
        .route(COMMITS_PATH, get(commits))
        .route(COMMIT_PATH, get(commit))
        .route(COMMIT_FILES_PATH, get(commit_files))
        .merge(merging::router())
        .merge(projects::router())
        .merge(reviews::router())
        .merge(graph::router())
        .route("/api/health", get(StatusCode::OK))
        .route("/api/samples", get(list))
        .route("/api/account", get(account).put(connect).delete(disconnect))
        .with_state(Shared::default())
}

async fn provider(_user: User) -> Json<Provider> {
    Json(Provider {
        name: "Example Git".into(),
        addresses: vec![ADDRESS.into()],
        projects: true,
        reviews: true,
        graph: true,
        discussions: false,
        commits: true,
        merging: true,
    })
}

#[derive(Deserialize)]
pub struct Asked {
    pub url: String,
}

async fn review(
    user: User,
    State(memory): State<Shared>,
    Query(asked): Query<Asked>,
) -> Result<Json<Review>, Refusal> {
    Ok(Json(find(user, &memory, &asked.url).await?.review()))
}

/// Samples have only their newest version, so that's what is answered whichever was asked for.
async fn files(
    user: User,
    State(memory): State<Shared>,
    Query(asked): Query<Asked>,
) -> Result<Json<Files>, Refusal> {
    Ok(Json(find(user, &memory, &asked.url).await?.files()))
}

async fn commits(
    user: User,
    State(memory): State<Shared>,
    Query(asked): Query<Asked>,
) -> Result<Json<Commits>, Refusal> {
    Ok(Json(find(user, &memory, &asked.url).await?.commits()))
}

async fn commit(
    user: User,
    State(memory): State<Shared>,
    Path(id): Path<String>,
    Query(asked): Query<Asked>,
) -> Result<Json<Commit>, Refusal> {
    let sample = find(user, &memory, &asked.url).await?;
    sample.commit(&id).map(Json).ok_or_else(no_commit)
}

async fn commit_files(
    user: User,
    State(memory): State<Shared>,
    Path(id): Path<String>,
    Query(asked): Query<Asked>,
) -> Result<Json<Files>, Refusal> {
    let sample = find(user, &memory, &asked.url).await?;
    sample.commit_files(&id).map(Json).ok_or_else(no_commit)
}

pub fn no_commit() -> Refusal {
    let error = format!("{HOST} doesn’t have this commit any more.");
    Refusal::new(StatusCode::NOT_FOUND, error)
}

/// The sample at the address, once it has behaved as it's made to.
pub async fn find(User(user): User, memory: &Memory, url: &str) -> Result<Sample, Refusal> {
    let number = samples::number_in(url).ok_or_else(|| {
        let error = format!("That isn’t the address of a merge request at {HOST}.");
        Refusal::new(StatusCode::BAD_REQUEST, error)
    })?;
    let mut sample = samples::all()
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
        Behaviour::NeedsAccount if !memory.accounts.lock().unwrap().contains(&user) => {
            return Err(Refusal(
                StatusCode::FORBIDDEN,
                Error {
                    error: format!("Connect your account at {HOST} first."),
                    connect: Some("/connect".into()),
                    unsure: false,
                    outdated: false,
                },
            ));
        }
        Behaviour::NeedsAccount => {}
    }
    memory.changes.lock().unwrap().put_on(&mut sample, user);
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

async fn account(User(user): User, State(memory): State<Shared>) -> Json<Account> {
    let connected = memory.accounts.lock().unwrap().contains(&user);
    Json(Account { connected })
}

async fn connect(User(user): User, State(memory): State<Shared>) -> StatusCode {
    memory.accounts.lock().unwrap().insert(user);
    StatusCode::NO_CONTENT
}

async fn disconnect(User(user): User, State(memory): State<Shared>) -> StatusCode {
    memory.accounts.lock().unwrap().remove(&user);
    StatusCode::NO_CONTENT
}
