use axum::{
    Json, Router,
    extract::{Path, Query, State},
    response::Response,
    routing::get,
};
use serde_json::{Value, json};

use crate::{
    Shared,
    auth::Caller,
    diff::Kind,
    error::{ApiError, ApiResult},
    model::{Project, time},
    paging::Paging,
    params::Params,
    projects::visible_project,
    repository::{Commit, DEFAULT_BRANCH, Order},
    versions::{DiffForm, file_json},
};

const COMMITS: &str = "/projects/{project}/repository/commits";

pub fn router() -> Router<Shared> {
    Router::new()
        .route(COMMITS, get(commits))
        .route(&format!("{COMMITS}/{{commit}}"), get(commit))
        .route(&format!("{COMMITS}/{{commit}}/diff"), get(diff))
}

async fn commits(
    State(mock): State<Shared>,
    caller: Caller,
    Path(project): Path<String>,
    paging: Paging,
    params: Params,
) -> ApiResult<Response> {
    let user = caller.reader()?;
    let order = match params.choice("order", &["default", "topo"])? {
        "topo" => Order::Topological,
        _ => Order::Chronological,
    };
    let everything = params.flag("all")?.unwrap_or(false);
    let name = params.text("ref_name")?.filter(|name| !name.is_empty());

    let gitlab = mock.gitlab();
    let project = visible_project(&gitlab, user, &project)?;
    let commits = if everything {
        project.repository.log_of_everything(order)
    } else {
        let name = name.as_deref().unwrap_or(DEFAULT_BRANCH);
        project.repository.log(name, order)
    };
    Ok(paging.answer_without_total(&commits, |commit| {
        commit_json(commit, project, &mock.url.base)
    }))
}

async fn commit(
    State(mock): State<Shared>,
    caller: Caller,
    Path((project, name)): Path<(String, String)>,
    params: Params,
) -> ApiResult<Json<Value>> {
    let user = caller.reader()?;
    let with_stats = params.flag("stats")?.unwrap_or(true);
    let gitlab = mock.gitlab();
    let project = visible_project(&gitlab, user, &project)?;
    let commit = find_commit(project, &name)?;
    let mut body = commit_json(commit, project, &mock.url.base);
    if with_stats {
        body["stats"] = stats_json(commit);
    }
    body["status"] = Value::Null;
    body["project_id"] = project.id.into();
    body["last_pipeline"] = Value::Null;
    Ok(Json(body))
}

async fn diff(
    State(mock): State<Shared>,
    caller: Caller,
    Path((project, name)): Path<(String, String)>,
    Query(form): Query<DiffForm>,
    paging: Paging,
) -> ApiResult<Response> {
    let user = caller.reader()?;
    let gitlab = mock.gitlab();
    let project = visible_project(&gitlab, user, &project)?;
    let commit = find_commit(project, &name)?;
    Ok(paging.answer(&commit.changes_to_first_parent, |file| {
        let mut body = file_json(file, form.headers());
        body["generated_file"] = Value::Null;
        body
    }))
}

fn find_commit<'a>(project: &'a Project, name: &str) -> ApiResult<&'a Commit> {
    let commit = project.repository.find(name);
    commit.ok_or_else(|| ApiError::not_found("Commit"))
}

pub fn commit_json(commit: &Commit, project: &Project, url: &str) -> Value {
    let signature = &commit.signature;
    json!({
        "id": commit.id,
        "short_id": commit.id[..8],
        "created_at": time(signature.committed_at),
        "parent_ids": commit.parents,
        "title": title(&commit.message),
        "message": commit.message,
        "author_name": signature.author.name,
        "author_email": signature.author.email,
        "authored_date": time(signature.authored_at),
        "committer_name": signature.committer.name,
        "committer_email": signature.committer.email,
        "committed_date": time(signature.committed_at),
        "trailers": {},
        "extended_trailers": {},
        "web_url": format!("{url}/{}/-/commit/{}", project.path, commit.id),
    })
}

pub fn merge_request_commit_json(commit: &Commit, project: &Project, url: &str) -> Value {
    let mut body = commit_json(commit, project, url);
    body["parent_ids"] = json!([]);
    body
}

fn title(message: &str) -> &str {
    if message.trim().is_empty() {
        return "No commit message";
    }
    message.split(['\r', '\n']).next().unwrap_or_default()
}

fn stats_json(commit: &Commit) -> Value {
    let count = |kind| {
        let files = commit.changes_to_first_parent.iter();
        let lines = files.flat_map(|file| &file.lines);
        lines.filter(|line| line.kind == kind).count()
    };
    let (additions, deletions) = (count(Kind::Added), count(Kind::Removed));
    json!({
        "additions": additions,
        "deletions": deletions,
        "total": additions + deletions,
    })
}
