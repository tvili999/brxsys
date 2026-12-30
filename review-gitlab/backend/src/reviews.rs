//! The review provider API (see `repos/provider-api`): merge requests, read from their
//! server with the user's own token each time. Nothing of them is kept.

use axum::{Json, Router, extract::State, http::StatusCode, routing::get};
use brxsys_review_provider_api::{
    Change, FILES_PATH, File, Files, NoDiff, PROVIDER_PATH, Provider, REVIEW_PATH, Review,
    State as ReviewState,
};
use reqwest::Url;
use serde::{Deserialize, de::DeserializeOwned};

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
        .route(FILES_PATH, get(files))
}

async fn provider(_user: User, State(state): State<AppState>) -> Result<Json<Provider>, Refusal> {
    let servers = state.store.servers().await?;
    Ok(Json(Provider {
        name: "GitLab".into(),
        addresses: servers.into_iter().map(|server| server.address).collect(),
        projects: true,
        reviews: true,
        graph: false,
        discussions: true,
        commits: true,
        merging: true,
    }))
}

#[derive(Deserialize)]
pub struct Asked {
    pub url: String,
    #[serde(default)]
    pub version: String,
    /// Of a new comment.
    pub key: Option<String>,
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

async fn files(
    user: User,
    State(state): State<AppState>,
    Query(asked): Query<Asked>,
) -> Result<Json<Files>, Refusal> {
    let opened = open(user, &state, &asked.url).await?;
    let found = opened.files(&asked.version).await;
    found.map(Json).map_err(|failure| opened.refusal(failure))
}

/// A merge request, ready to be asked for with the user's token.
pub struct Opened<'a> {
    pub server: Server,
    pub session: Session<'a>,
    pub at: address::MergeRequest,
}

pub async fn open<'a>(user: User, state: &'a AppState, url: &str) -> Result<Opened<'a>, Refusal> {
    let server = server_of(state, url).await?;
    let at = address::merge_request(url, &server.address).ok_or_else(|| {
        let name = address::short(&server.address);
        let error = format!("This isn’t the address of a merge request at {name}.");
        Refusal::new(StatusCode::BAD_REQUEST, error)
    })?;
    let session = connect(user, state, &server).await?;
    Ok(Opened {
        server,
        session,
        at,
    })
}

pub async fn server_of(state: &AppState, url: &str) -> Result<Server, Refusal> {
    let mut servers = state.store.servers().await?;
    let address = address::server_of(url, servers.iter().map(|it| it.address.as_str()));
    let Some(at) = servers
        .iter()
        .position(|it| Some(it.address.as_str()) == address)
    else {
        return Err(Refusal::new(
            StatusCode::BAD_REQUEST,
            "No GitLab server is set up for this address. Add it in the GitLab package’s settings.",
        ));
    };
    Ok(servers.swap_remove(at))
}

pub async fn connect<'a>(
    User(user): User,
    state: &'a AppState,
    server: &Server,
) -> Result<Session<'a>, Refusal> {
    let Some(token) = state.store.token(server.id, user, &server.address).await? else {
        let name = address::short(&server.address);
        let error = format!("Connect your account at {name} first.");
        return Err(Refusal::connect(error, connect_page(server, None)));
    };
    state
        .gitlab
        .session(&server.address, Some(token))
        .map_err(|failure| refusal(server, &failure))
}

pub fn refusal(server: &Server, failure: &Failure) -> Refusal {
    let says = failure.says(&server.address);
    match failure {
        Failure::Token(refused) => Refusal::connect(says, connect_page(server, Some(*refused))),
        _ => Refusal::new(failure.status(), says),
    }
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
    pub fn url(&self, rest: &[&str]) -> Url {
        let iid = self.at.iid.to_string();
        let parts = ["projects", &self.at.project, "merge_requests", &iid];
        self.session.url(&[&parts, rest].concat())
    }

    /// By the project's id: GitLab takes no changes at the address a project had before it moved.
    pub fn url_in(&self, project: u64, rest: &[&str]) -> Url {
        let (project, iid) = (project.to_string(), self.at.iid.to_string());
        let parts = ["projects", &project, "merge_requests", &iid];
        self.session.url(&[&parts, rest].concat())
    }

    pub fn refusal(&self, failure: Failure) -> Refusal {
        let address = &self.server.address;
        match failure {
            Failure::NotFound => Refusal::new(
                StatusCode::NOT_FOUND,
                format!(
                    "{} has no merge request !{} in {} that your account can see.",
                    address::short(address),
                    self.at.iid,
                    self.at.project
                ),
            ),
            Failure::Unsure(failure) => self.refusal(*failure).unsure(),
            _ => refusal(&self.server, &failure),
        }
    }

    /// Newest first.
    pub async fn versions(&self) -> Result<Vec<Version>, Failure> {
        self.session.list(&self.url(&["versions"])).await
    }

    pub fn version_url(&self, version: &Version) -> Url {
        self.url(&["versions", &version.id.to_string()])
    }

    pub async fn diffs(&self, version: &Version) -> Result<Vec<Diff>, Failure> {
        let url = with_names(self.version_url(version));
        let whole: Whole = self.session.get(&url).await?;
        Ok(whole.diffs)
    }

    pub async fn version_or_newest(&self, asked: &str) -> Result<Option<Shown>, Failure> {
        let mut versions = self.versions().await?;
        let at = versions.iter().position(|it| it.commits.name() == asked);
        let at = at.unwrap_or(0);
        Ok((at < versions.len()).then(|| Shown {
            version: versions.swap_remove(at),
            is_newest: at == 0,
        }))
    }

    pub async fn list_if_newest<T: DeserializeOwned>(
        &self,
        shown: &Shown,
        url: Url,
    ) -> Result<Option<Vec<T>>, Failure> {
        if !shown.is_newest {
            return Ok(None);
        }
        let read = self.session.list(&url).await?;
        // A push while the pages were read would mix two versions.
        let mut newest = self.url(&["versions"]);
        newest.query_pairs_mut().append_pair("per_page", "1");
        let newest: Vec<Version> = self.session.get(&newest).await?;
        let same = newest.first().is_some_and(|it| it.id == shown.version.id);
        Ok(same.then_some(read))
    }

    async fn files(&self, asked: &str) -> Result<Files, Failure> {
        let Some(shown) = self.version_or_newest(asked).await? else {
            // GitLab is still looking at a new merge request.
            return Ok(Files {
                version: String::new(),
                files: vec![],
                incomplete: false,
            });
        };
        let newest = self.list_if_newest(&shown, with_names(self.url(&["diffs"])));
        let version = &shown.version;
        let diffs: Vec<Diff> = match newest.await? {
            Some(diffs) => diffs,
            None => self.diffs(version).await?,
        };
        Ok(Files {
            version: version.commits.name(),
            files: diffs.into_iter().map(Diff::file).collect(),
            incomplete: !matches!(version.state.as_deref(), None | Some("collected" | "empty")),
        })
    }
}

pub struct Shown {
    pub version: Version,
    is_newest: bool,
}

/// Asks for diffs in the unified format.
pub fn with_names(mut url: Url) -> Url {
    url.query_pairs_mut().append_pair("unidiff", "true");
    url
}

/// The commits that a version is between. GitLab has none yet for a new merge request.
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct Commits {
    #[serde(alias = "base_commit_sha")]
    pub base_sha: Option<String>,
    #[serde(alias = "start_commit_sha")]
    pub start_sha: Option<String>,
    #[serde(alias = "head_commit_sha")]
    pub head_sha: Option<String>,
}

impl Commits {
    /// The version's name for the viewer.
    pub fn name(&self) -> String {
        match (&self.base_sha, &self.start_sha, &self.head_sha) {
            (Some(base), Some(start), Some(head)) => format!("{base}-{start}-{head}"),
            _ => String::new(),
        }
    }
}

#[derive(Deserialize)]
pub struct MergeRequest {
    pub iid: u64,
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
    pub fn review(self, asked: &address::MergeRequest, server: &str) -> Result<Review, Failure> {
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

#[derive(Deserialize)]
pub struct Version {
    id: u64,
    #[serde(flatten)]
    pub commits: Commits,
    /// `collected`, `empty`, or why it doesn't have all the files, e.g. `overflow`.
    state: Option<String>,
}

/// A version with its files.
#[derive(Deserialize)]
struct Whole {
    diffs: Vec<Diff>,
}

#[derive(Deserialize)]
pub struct Diff {
    old_path: String,
    new_path: String,
    new_file: bool,
    deleted_file: bool,
    renamed_file: bool,
    diff: Option<String>,
    // Older servers don't say these.
    too_large: Option<bool>,
    collapsed: Option<bool>,
    generated_file: Option<bool>,
}

impl Diff {
    pub fn file(self) -> File {
        let change = match (self.new_file, self.deleted_file, self.renamed_file) {
            (true, ..) => Change::Added,
            (_, true, _) => Change::Deleted,
            (.., true) => Change::Renamed,
            _ => Change::Changed,
        };
        let text = self.diff.unwrap_or_default();
        // What's before it are the files' names.
        let from = match text.starts_with("@@ ") {
            true => Some(0),
            false => text.find("\n@@ ").map(|at| at + 1),
        };
        let diff = from.map_or("", |from| &text[from..]);
        let no_diff = if self.too_large == Some(true) || self.collapsed == Some(true) {
            Some(NoDiff::TooLarge)
        } else if from.is_none() && text.starts_with("Binary files ") {
            Some(NoDiff::Binary)
        } else {
            None
        };
        let count = |sign| diff.lines().filter(|line| line.starts_with(sign)).count() as u32;
        let known = no_diff.is_none();
        File {
            change,
            added: known.then(|| count('+')),
            removed: known.then(|| count('-')),
            diff: known.then(|| diff.to_owned()),
            no_diff,
            generated: self.generated_file == Some(true),
            old_path: self.old_path,
            new_path: self.new_path,
        }
    }
}
