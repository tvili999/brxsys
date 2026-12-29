//! The review provider API (see `merge-requests/provider-api`): merge requests, read from their
//! server with the user's own token each time. Nothing of them is kept.

use axum::{Json, Router, extract::State, http::StatusCode, routing::get};
use brxsys_review_provider_api::{
    PROVIDER_PATH, Provider, REVIEW_PATH, Review, State as ReviewState,
};
use reqwest::Url;
use serde::Deserialize;

use crate::{
    AppState, address,
    error::{Query, Refusal},
    gitlab::{Failure, Refused, Session},
    store::Server,
    user::User,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route(PROVIDER_PATH, get(provider))
        .route(REVIEW_PATH, get(review))
}

async fn provider(_user: User, State(state): State<AppState>) -> Result<Json<Provider>, Refusal> {
    let servers = state.store.servers().await?;
    Ok(Json(Provider {
        name: "GitLab".into(),
        addresses: servers.into_iter().map(|server| server.address).collect(),
    }))
}

#[derive(Deserialize)]
struct Asked {
    url: String,
}

async fn review(
    user: User,
    State(state): State<AppState>,
    Query(asked): Query<Asked>,
) -> Result<Json<Review>, Refusal> {
    let opened = open(user, &state, &asked.url).await?;
    let read = async || {
        let found: MergeRequest = opened.session.get(&opened.url(&[])).await?;
        found.review(&opened.at, &opened.server.address)
    };
    read()
        .await
        .map(Json)
        .map_err(|failure| opened.refusal(failure))
}

/// A merge request, ready to be asked for with the user's token.
struct Opened<'a> {
    server: Server,
    session: Session<'a>,
    at: address::MergeRequest,
}

async fn open<'a>(User(user): User, state: &'a AppState, url: &str) -> Result<Opened<'a>, Refusal> {
    let wrong = |error: String| Refusal::new(StatusCode::BAD_REQUEST, error);
    let mut servers = state.store.servers().await?;
    let address = address::server_of(url, servers.iter().map(|it| it.address.as_str()));
    let Some(at) = servers
        .iter()
        .position(|it| Some(it.address.as_str()) == address)
    else {
        return Err(wrong(
            "No GitLab server is set up for this address. Add it in the GitLab package’s settings."
                .into(),
        ));
    };
    let server = servers.swap_remove(at);
    let name = address::short(&server.address);
    let at = address::merge_request(url, &server.address).ok_or_else(|| {
        wrong(format!(
            "This isn’t the address of a merge request at {name}."
        ))
    })?;
    let Some(token) = state.store.token(server.id, user, &server.address).await? else {
        let error = format!("Connect your account at {name} first.");
        return Err(Refusal::connect(error, connect_page(&server, None)));
    };
    let session = state
        .gitlab
        .session(&server.address, Some(token))
        .map_err(|failure| Refusal::new(failure.status(), failure.says(&server.address)))?;
    Ok(Opened {
        server,
        session,
        at,
    })
}

/// The page to connect an account, which says what's wrong with the token there was.
fn connect_page(server: &Server, refused: Option<Refused>) -> String {
    let why = match refused {
        None => "",
        Some(Refused::Expired) => "&why=expired",
        Some(Refused::Revoked) => "&why=revoked",
        Some(Refused::Unknown) => "&why=unknown",
        Some(Refused::Scope) => "&why=scope",
    };
    format!("/connect?server={}{why}", server.id)
}

impl Opened<'_> {
    /// Of the merge request in the API, or of something in it.
    fn url(&self, rest: &[&str]) -> Url {
        let iid = self.at.iid.to_string();
        let parts = ["projects", &self.at.project, "merge_requests", &iid];
        self.session.url(&[&parts, rest].concat())
    }

    fn refusal(&self, failure: Failure) -> Refusal {
        let address = &self.server.address;
        match failure {
            Failure::Token(refused) => Refusal::connect(
                failure.says(address),
                connect_page(&self.server, Some(refused)),
            ),
            Failure::NotFound => Refusal::new(
                StatusCode::NOT_FOUND,
                format!(
                    "{} has no merge request !{} in {} that your account can see.",
                    address::short(address),
                    self.at.iid,
                    self.at.project
                ),
            ),
            _ => Refusal::new(failure.status(), failure.says(address)),
        }
    }
}

/// The commits that a version is between. GitLab has none yet for a new merge request.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Commits {
    base_sha: Option<String>,
    start_sha: Option<String>,
    head_sha: Option<String>,
}

impl Commits {
    /// The version's name for the viewer.
    fn name(&self) -> String {
        match (&self.base_sha, &self.start_sha, &self.head_sha) {
            (Some(base), Some(start), Some(head)) => format!("{base}-{start}-{head}"),
            _ => String::new(),
        }
    }
}

#[derive(Deserialize)]
struct MergeRequest {
    iid: u64,
    title: String,
    state: String,
    #[serde(default)]
    draft: bool,
    author: Option<Author>,
    source_branch: String,
    target_branch: String,
    web_url: String,
    diff_refs: Option<Commits>,
}

#[derive(Deserialize)]
struct Author {
    name: String,
}

impl MergeRequest {
    fn review(self, asked: &address::MergeRequest, server: &str) -> Result<Review, Failure> {
        let state = match self.state.as_str() {
            "opened" | "locked" if self.draft => ReviewState::Draft,
            "opened" | "locked" => ReviewState::Open,
            "merged" => ReviewState::Merged,
            "closed" => ReviewState::Closed,
            _ => return Err(Failure::Nonsense),
        };
        // The viewer links to it, so only a merge request's page on the server is taken from it.
        let named = address::merge_request(&self.web_url, server);
        Ok(Review {
            title: self.title,
            number: format!("!{}", self.iid),
            state,
            author: self.author.map_or_else(String::new, |author| author.name),
            source_branch: self.source_branch,
            target_branch: self.target_branch,
            url: named.as_ref().unwrap_or(asked).page(server),
            version: self.diff_refs.unwrap_or_default().name(),
        })
    }
}
