use std::collections::HashSet;

use axum::{Json, Router, extract::Path, http::StatusCode, routing::get};
use brxsys_review_provider_api::{
    Files, HISTORY_PATH, History, PROJECT_COMMIT_FILES_PATH, PROJECT_COMMIT_PATH, ProjectCommit,
    REFS_PATH, Refs,
};
use serde::Deserialize;

use crate::{
    api::{Query, Refusal, no_commit},
    projects,
    samples::history,
    user::User,
};

const PER_PAGE: usize = 15;

pub fn router<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route(REFS_PATH, get(refs))
        .route(HISTORY_PATH, get(commits))
        .route(PROJECT_COMMIT_PATH, get(commit))
        .route(PROJECT_COMMIT_FILES_PATH, get(commit_files))
}

#[derive(Deserialize)]
struct Asked {
    url: String,
}

async fn refs(_user: User, Query(asked): Query<Asked>) -> Result<Json<Refs>, Refusal> {
    let project = projects::find(&asked.url).await?;
    Ok(Json(history::refs(&project.url)))
}

#[derive(Deserialize)]
struct AskedPage {
    url: String,
    from: Option<String>,
    page: Option<usize>,
}

async fn commits(_user: User, Query(asked): Query<AskedPage>) -> Result<Json<History>, Refusal> {
    let page = asked.page.unwrap_or(1);
    if page == 0 {
        let error = "There’s no such page.";
        return Err(Refusal::new(StatusCode::BAD_REQUEST, error));
    }
    let project = projects::find(&asked.url).await?;
    let mut all = history::commits(&project.url);
    if let Some(from) = asked.from {
        all = built_on(from, all);
    }
    let end = page.saturating_mul(PER_PAGE);
    Ok(Json(History {
        next: (end < all.len()).then(|| (page + 1).to_string()),
        commits: all.into_iter().take(end).skip(end - PER_PAGE).collect(),
    }))
}

fn built_on(from: String, children_first: Vec<ProjectCommit>) -> Vec<ProjectCommit> {
    let mut wanted = HashSet::from([from]);
    let mut found = children_first;
    found.retain(|it| {
        let is_wanted = wanted.contains(&it.commit.id);
        if is_wanted {
            wanted.extend(it.parents.iter().cloned());
        }
        is_wanted
    });
    found
}

async fn commit(
    _user: User,
    Path(id): Path<String>,
    Query(asked): Query<Asked>,
) -> Result<Json<ProjectCommit>, Refusal> {
    let project = projects::find(&asked.url).await?;
    let mut all = history::commits(&project.url).into_iter();
    all.find(|it| it.commit.id == id)
        .map(Json)
        .ok_or_else(no_commit)
}

async fn commit_files(
    _user: User,
    Path(id): Path<String>,
    Query(asked): Query<Asked>,
) -> Result<Json<Files>, Refusal> {
    let project = projects::find(&asked.url).await?;
    let files = history::files(&project.url, &id).ok_or_else(no_commit)?;
    Ok(Json(Files {
        version: id,
        files,
        incomplete: false,
    }))
}
