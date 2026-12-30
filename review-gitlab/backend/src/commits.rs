use axum::{Json, Router, extract::State, http::StatusCode, routing::get};
use brxsys_review_provider_api::{
    COMMIT_FILES_PATH, COMMIT_PATH, COMMITS_PATH, Commit, Commits, Files,
};
use reqwest::Url;
use serde::Deserialize;

use crate::{
    AppState, address,
    error::{Path, Query, Refusal},
    gitlab::{Failure, Session},
    reviews::{Asked, Diff, Opened, open, refusal, with_names},
    store::Server,
    user::User,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route(COMMITS_PATH, get(commits))
        .route(COMMIT_PATH, get(commit))
        .route(COMMIT_FILES_PATH, get(commit_files))
}

async fn commits(
    user: User,
    State(state): State<AppState>,
    Query(asked): Query<Asked>,
) -> Result<Json<Commits>, Refusal> {
    let opened = open(user, &state, &asked.url).await?;
    let found = opened.commits(&asked.version).await;
    found.map(Json).map_err(|failure| opened.refusal(failure))
}

async fn commit(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(asked): Query<Asked>,
) -> Result<Json<Commit>, Refusal> {
    let opened = open(user, &state, &asked.url).await?;
    let repository = opened.repository();
    let found = repository.commit(&id).await;
    found
        .map(|found| Json(found.commit()))
        .map_err(|failure| repository.refusal(&id, &failure))
}

async fn commit_files(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(asked): Query<Asked>,
) -> Result<Json<Files>, Refusal> {
    let opened = open(user, &state, &asked.url).await?;
    let repository = opened.repository();
    let found = repository.files(&id).await;
    found
        .map(Json)
        .map_err(|failure| repository.refusal(&id, &failure))
}

const SHORT_ID: usize = 8;

pub fn is_whole_id(id: &str) -> bool {
    matches!(id.len(), 40 | 64) && id.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub struct Repository<'a> {
    pub server: &'a Server,
    pub session: &'a Session<'a>,
    pub project: &'a str,
}

impl Repository<'_> {
    pub fn url(&self, rest: &[&str]) -> Url {
        let parts = ["projects", self.project, "repository"];
        self.session.url(&[&parts, rest].concat())
    }

    fn commit_url(&self, id: &str, rest: &[&str]) -> Result<Url, Failure> {
        if !is_whole_id(id) {
            return Err(Failure::NotFound);
        }
        Ok(self.url(&[&["commits", id], rest].concat()))
    }

    pub async fn commit(&self, id: &str) -> Result<Listed, Failure> {
        self.session.get(&self.commit_url(id, &[])?).await
    }

    pub async fn files(&self, id: &str) -> Result<Files, Failure> {
        let url = with_names(self.commit_url(id, &["diff"])?);
        let diffs: Vec<Diff> = self.session.list(&url).await?;
        Ok(Files {
            version: id.to_owned(),
            files: diffs.into_iter().map(Diff::file).collect(),
            incomplete: false,
        })
    }

    pub fn refusal(&self, id: &str, failure: &Failure) -> Refusal {
        if *failure != Failure::NotFound {
            return refusal(self.server, failure);
        }
        let short: String = id.chars().take(SHORT_ID).collect();
        let name = address::short(&self.server.address);
        let error = format!("{name} has no commit {short} that your account can see.");
        Refusal::new(StatusCode::NOT_FOUND, error)
    }
}

impl Opened<'_> {
    fn repository(&self) -> Repository<'_> {
        Repository {
            server: &self.server,
            session: &self.session,
            project: &self.at.project,
        }
    }

    async fn commits(&self, asked: &str) -> Result<Commits, Failure> {
        let Some(shown) = self.version_or_newest(asked).await? else {
            return Ok(Commits {
                version: String::new(),
                commits: vec![],
            });
        };
        let newest = self.list_if_newest(&shown, self.url(&["commits"])).await?;
        let newest_first: Vec<Listed> = match newest {
            Some(commits) => commits,
            None => {
                let url = self.version_url(&shown.version);
                let whole: WithCommits = self.session.get(&url).await?;
                whole.commits
            }
        };
        Ok(Commits {
            version: shown.version.commits.name(),
            commits: newest_first.into_iter().rev().map(Listed::commit).collect(),
        })
    }
}

#[derive(Deserialize)]
struct WithCommits {
    commits: Vec<Listed>,
}

#[derive(Deserialize)]
pub struct Listed {
    pub id: String,
    #[serde(default)]
    pub parent_ids: Vec<String>,
    author_name: String,
    authored_date: String,
    message: String,
    stats: Option<Stats>,
}

#[derive(Deserialize)]
struct Stats {
    additions: u32,
    deletions: u32,
}

impl Listed {
    pub fn commit(self) -> Commit {
        Commit {
            id: self.id,
            author: self.author_name,
            created_at: self.authored_date,
            message: self.message,
            added: self.stats.as_ref().map(|stats| stats.additions),
            removed: self.stats.as_ref().map(|stats| stats.deletions),
        }
    }
}
