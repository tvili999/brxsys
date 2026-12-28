//! The versions of a merge request and their files.

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    routing::get,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    Shared,
    auth::Caller,
    diff::File,
    error::{ApiError, ApiResult},
    merge_requests::{PATH, find},
    model::{MergeRequest, Version, sha, time},
};

pub fn router() -> Router<Shared> {
    Router::new()
        .route(&format!("{PATH}/versions"), get(versions))
        .route(&format!("{PATH}/versions/{{version}}"), get(version))
}

#[derive(Deserialize)]
struct DiffForm {
    /// `true` for diffs that start with the file names.
    unidiff: Option<String>,
}

impl DiffForm {
    fn headers(&self) -> bool {
        matches!(self.unidiff.as_deref(), Some("true" | "1"))
    }
}

/// Newest first.
async fn versions(
    State(mock): State<Shared>,
    caller: Caller,
    Path((project, iid)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let user = caller.reader()?;
    let gitlab = mock.gitlab();
    let merge_request = &gitlab.merge_requests[find(&gitlab, user, &project, &iid)?];
    let versions = merge_request.versions.iter().rev();
    Ok(Json(
        versions
            .map(|version| version_json(merge_request, version))
            .collect(),
    ))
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
    let author = gitlab.user(merge_request.author);
    let head = &version.refs.head;
    let commit = json!({
        "id": head,
        "short_id": head[..8],
        "created_at": time(version.created_at),
        "parent_ids": [],
        "title": merge_request.title,
        "message": merge_request.title,
        "author_name": author.name,
        "author_email": format!("{}@example.com", author.username),
        "authored_date": time(version.created_at),
        "committer_name": author.name,
        "committer_email": format!("{}@example.com", author.username),
        "committed_date": time(version.created_at),
    });
    let mut body = version_json(merge_request, version);
    body["commits"] = version
        .files
        .iter()
        .take(1)
        .map(|_| commit.clone())
        .collect();
    body["diffs"] = version
        .files
        .iter()
        .map(|file| file_json(file, form.headers()))
        .collect();
    Ok(Json(body))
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

fn file_json(file: &File, headers: bool) -> Value {
    let mode = |there| if there { "100644" } else { "0" };
    json!({
        "diff": file.diff(headers),
        "collapsed": false,
        "too_large": false,
        "new_path": file.new_path,
        "old_path": file.old_path,
        "a_mode": mode(file.old.is_some()),
        "b_mode": mode(file.new.is_some()),
        "new_file": file.old.is_none(),
        "renamed_file": file.old_path != file.new_path,
        "deleted_file": file.new.is_none(),
        "generated_file": false,
    })
}
