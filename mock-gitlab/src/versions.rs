//! The versions of a merge request and their files.

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    response::Response,
    routing::get,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    Shared,
    auth::Caller,
    commits::merge_request_commit_json,
    diff::{Content, File},
    error::{ApiError, ApiResult},
    merge_requests::{PATH, find},
    model::{MergeRequest, Version, sha, time},
    paging::Paging,
};

pub fn router() -> Router<Shared> {
    Router::new()
        .route(&format!("{PATH}/versions"), get(versions))
        .route(&format!("{PATH}/versions/{{version}}"), get(version))
        .route(&format!("{PATH}/diffs"), get(diffs))
        .route(&format!("{PATH}/commits"), get(commits))
}

#[derive(Deserialize)]
pub struct DiffForm {
    /// `true` for diffs that start with the file names.
    unidiff: Option<String>,
}

impl DiffForm {
    pub fn headers(&self) -> bool {
        matches!(self.unidiff.as_deref(), Some("true" | "1"))
    }
}

/// Newest first.
async fn versions(
    State(mock): State<Shared>,
    caller: Caller,
    Path((project, iid)): Path<(String, String)>,
    paging: Paging,
) -> ApiResult<Response> {
    let user = caller.reader()?;
    let gitlab = mock.gitlab();
    let merge_request = &gitlab.merge_requests[find(&gitlab, user, &project, &iid)?];
    let versions: Vec<&Version> = merge_request.versions.iter().rev().collect();
    Ok(paging.answer(&versions, |version| version_json(merge_request, version)))
}

/// One version with all its files: this endpoint has no pages.
async fn version(
    State(mock): State<Shared>,
    caller: Caller,
    Path((project, iid, id)): Path<(String, String, String)>,
    Query(form): Query<DiffForm>,
) -> ApiResult<Json<Value>> {
    let user = caller.reader()?;
    let id: u64 = id
        .parse()
        .map_err(|_| ApiError::invalid("version_id is invalid"))?;
    let gitlab = mock.gitlab();
    let merge_request = &gitlab.merge_requests[find(&gitlab, user, &project, &iid)?];
    let version = merge_request
        .versions
        .iter()
        .find(|version| version.id == id)
        .ok_or_else(ApiError::no_record)?;
    let project = gitlab.project(merge_request.project);
    let refs = &version.refs;
    let commits = project.repository.commits_between(&refs.base, &refs.head);
    let mut body = version_json(merge_request, version);
    body["commits"] = commits
        .into_iter()
        .map(|commit| merge_request_commit_json(commit, project, &mock.url.base))
        .collect();
    body["diffs"] = version
        .files
        .iter()
        .map(|file| file_json(file, form.headers()))
        .collect();
    Ok(Json(body))
}

/// The files of the newest version.
async fn diffs(
    State(mock): State<Shared>,
    caller: Caller,
    Path((project, iid)): Path<(String, String)>,
    Query(form): Query<DiffForm>,
    paging: Paging,
) -> ApiResult<Response> {
    let user = caller.reader()?;
    let gitlab = mock.gitlab();
    let merge_request = &gitlab.merge_requests[find(&gitlab, user, &project, &iid)?];
    let files = &merge_request.latest().files;
    Ok(paging.answer(files, |file| file_json(file, form.headers())))
}

async fn commits(
    State(mock): State<Shared>,
    caller: Caller,
    Path((project, iid)): Path<(String, String)>,
    paging: Paging,
) -> ApiResult<Response> {
    let user = caller.reader()?;
    let gitlab = mock.gitlab();
    let merge_request = &gitlab.merge_requests[find(&gitlab, user, &project, &iid)?];
    let project = gitlab.project(merge_request.project);
    let refs = &merge_request.latest().refs;
    let commits = project.repository.commits_between(&refs.base, &refs.head);
    Ok(paging.answer(&commits, |commit| {
        merge_request_commit_json(commit, project, &mock.url.base)
    }))
}

fn version_json(merge_request: &MergeRequest, version: &Version) -> Value {
    let empty = version.files.is_empty();
    json!({
        "id": version.id,
        "head_commit_sha": version.refs.head,
        "base_commit_sha": version.refs.base,
        "start_commit_sha": version.refs.start,
        "created_at": time(version.created_at),
        "merge_request_id": merge_request.id,
        "state": if empty { "empty" } else { "collected" },
        "real_size": version.files.len().to_string(),
        "patch_id_sha": (!empty).then(|| sha(&format!("patch of {}", version.refs.head))),
    })
}

pub fn file_json(file: &File, headers: bool) -> Value {
    let mode = |there| if there { "100644" } else { "0" };
    json!({
        "diff": file.diff(headers),
        "collapsed": file.content == Content::Collapsed,
        "too_large": file.content == Content::TooLarge,
        "new_path": file.new_path,
        "old_path": file.old_path,
        "a_mode": mode(file.old.is_some()),
        "b_mode": mode(file.new.is_some()),
        "new_file": file.old.is_none(),
        "renamed_file": file.old_path != file.new_path,
        "deleted_file": file.new.is_none(),
        "generated_file": file.generated,
    })
}
