use std::{cmp::Reverse, collections::HashSet};

use axum::{
    Router,
    extract::{Path, State},
    response::Response,
    routing::get,
};
use serde_json::{Value, json};

use crate::{
    Shared,
    auth::Caller,
    commits::commit_json,
    error::ApiResult,
    model::{DEVELOPER, MAINTAINER, Project, Time, time},
    paging::Paging,
    projects::visible_project,
    repository::{DEFAULT_BRANCH, Order, Tag},
};

pub fn router() -> Router<Shared> {
    Router::new()
        .route("/projects/{project}/repository/branches", get(branches))
        .route("/projects/{project}/repository/tags", get(tags))
}

async fn branches(
    State(mock): State<Shared>,
    caller: Caller,
    Path(project): Path<String>,
    paging: Paging,
) -> ApiResult<Response> {
    let user = caller.reader()?;
    let gitlab = mock.gitlab();
    let project = visible_project(&gitlab, user, &project)?;
    let on_default: HashSet<&str> = project
        .repository
        .log(DEFAULT_BRANCH, Order::Chronological)
        .into_iter()
        .map(|commit| commit.id.as_str())
        .collect();
    let branches: Vec<(&String, &String)> = project.repository.branches.iter().collect();
    Ok(paging.answer(&branches, |(name, head)| {
        let default = *name == DEFAULT_BRANCH;
        let needed = if default { MAINTAINER } else { DEVELOPER };
        json!({
            "name": name,
            "commit": commit_of(project, head, &mock.url.base),
            "merged": !default && on_default.contains(head.as_str()),
            "protected": default,
            "developers_can_push": false,
            "developers_can_merge": default && project.merging.developers_can_merge,
            "can_push": project.level(user) >= needed,
            "default": default,
            "web_url": format!("{}/{}/-/tree/{name}", mock.url.base, project.path),
        })
    }))
}

async fn tags(
    State(mock): State<Shared>,
    caller: Caller,
    Path(project): Path<String>,
    paging: Paging,
) -> ApiResult<Response> {
    let user = caller.reader()?;
    let gitlab = mock.gitlab();
    let project = visible_project(&gitlab, user, &project)?;
    let mut tags: Vec<&Tag> = project.repository.tags.iter().collect();
    tags.sort_by_key(|tag| Reverse(updated_at(project, tag)));
    Ok(paging.answer(&tags, |tag| {
        json!({
            "name": tag.name,
            "message": tag.message,
            "target": tag.target,
            "commit": commit_of(project, &tag.target, &mock.url.base),
            "release": null,
            "protected": false,
            "created_at": tag.created_at.map(time),
        })
    }))
}

fn updated_at(project: &Project, tag: &Tag) -> Option<Time> {
    let target = project.repository.find(&tag.target);
    tag.created_at
        .or_else(|| target.map(|commit| commit.signature.committed_at))
}

fn commit_of(project: &Project, id: &str, url: &str) -> Value {
    let commit = project.repository.find(id);
    json!(commit.map(|commit| commit_json(commit, project, url)))
}
