//! Merge requests: who can see them, and `GET` of one.

use axum::{
    Json, Router,
    extract::{Path, State},
    response::Response,
    routing::get,
};
use serde_json::{Value, json};

use crate::{
    Shared,
    auth::Caller,
    discussions::Kind,
    error::{ApiError, ApiResult},
    model::{Gitlab, MergeRequest, Project, time},
    paging::Paging,
    params::Params,
    projects::{find_project, visible_project},
    repository::DEFAULT_BRANCH,
};

pub const PATH: &str = "/projects/{project}/merge_requests/{iid}";

pub fn router() -> Router<Shared> {
    Router::new()
        .route(PATH, get(merge_request))
        .route("/projects/{project}/merge_requests", get(merge_requests))
}

/// Finds a merge request the way a path names it: the project by its id or its path. One the user
/// can't see is answered as if it weren't there.
pub fn find(gitlab: &Gitlab, user: Option<u64>, project: &str, iid: &str) -> ApiResult<usize> {
    locate(gitlab, project, iid, |project| project.visible_to(user))
}

pub fn locate(
    gitlab: &Gitlab,
    project: &str,
    iid: &str,
    visible: impl Fn(&Project) -> bool,
) -> ApiResult<usize> {
    let iid: u64 = iid
        .parse()
        .map_err(|_| ApiError::invalid("merge_request_iid is invalid"))?;
    let project = find_project(gitlab, project, visible)?;
    gitlab
        .merge_requests
        .iter()
        .position(|it| it.project == project.id && it.iid == iid)
        .ok_or_else(ApiError::no_record)
}

const LEFT_OUT_OF_LISTS: &[&str] = &[
    "changes_count",
    "diff_refs",
    "first_contribution",
    "head_pipeline",
    "merge_error",
    "subscribed",
    "user",
];

async fn merge_requests(
    State(mock): State<Shared>,
    caller: Caller,
    Path(project): Path<String>,
    paging: Paging,
    params: Params,
) -> ApiResult<Response> {
    let user = caller.reader()?;
    let state = params.choice("state", &["all", "opened", "closed", "locked", "merged"])?;
    let order = params.choice("order_by", &["created_at", "updated_at", "title"])?;
    let ascending = params.choice("sort", &["desc", "asc"])? == "asc";
    let words = params.words("search")?;
    let branch = params
        .text("source_branch")?
        .filter(|name| !name.is_empty());

    let gitlab = mock.gitlab();
    let project = visible_project(&gitlab, user, &project)?;
    let matches = |text: &str| {
        let text = text.to_lowercase();
        words.iter().all(|word| text.contains(word))
    };
    let mut found: Vec<&MergeRequest> = gitlab
        .merge_requests
        .iter()
        .filter(|it| it.project == project.id)
        .filter(|it| state == "all" || it.state == state)
        .filter(|it| branch.as_ref().is_none_or(|name| it.source_branch == *name))
        .filter(|it| matches(&it.title) || matches(it.description))
        .collect();
    found.sort_by_key(|it| it.id);
    match order {
        "updated_at" => found.sort_by_key(|it| it.updated_at),
        "title" => found.sort_by_key(|it| it.title.to_lowercase()),
        _ => found.sort_by_key(|it| it.created_at),
    }
    if !ascending {
        found.reverse();
    }
    Ok(paging.answer(&found, |it| {
        let mut body = merge_request_json(&gitlab, it, user, &mock.url.base);
        if let Value::Object(body) = &mut body {
            body.retain(|key, _| !LEFT_OUT_OF_LISTS.contains(&key.as_str()));
        }
        body
    }))
}

async fn merge_request(
    State(mock): State<Shared>,
    caller: Caller,
    Path((project, iid)): Path<(String, String)>,
    params: Params,
) -> ApiResult<Json<Value>> {
    let user = caller.reader()?;
    let with_commits_behind = params.flag("include_diverged_commits_count")? == Some(true);
    let with_rebase = params.flag("include_rebase_in_progress")? == Some(true);
    let gitlab = mock.gitlab();
    let merge_request = &gitlab.merge_requests[find(&gitlab, user, &project, &iid)?];
    let mut body = merge_request_json(&gitlab, merge_request, user, &mock.url.base);
    if with_commits_behind {
        body["diverged_commits_count"] = gitlab.commits_behind(merge_request).into();
    }
    if with_rebase {
        body["rebase_in_progress"] = merge_request.rebase.is_some().into();
    }
    Ok(Json(body))
}

pub fn merge_request_json(
    gitlab: &Gitlab,
    merge_request: &MergeRequest,
    user: Option<u64>,
    url: &str,
) -> Value {
    let project = gitlab.project(merge_request.project);
    let iid = merge_request.iid;
    let author = gitlab.user_json(merge_request.author, url);
    let refs = &merge_request.latest().refs;
    let merged = merge_request.merged.as_ref();
    let merged_by = merged.map(|merged| gitlab.user_json(merged.by, url));
    let closed = merge_request.state == "closed";
    let status = gitlab.detailed_merge_status(merge_request);
    let has_conflicts = gitlab.has_conflicts(merge_request);
    let merge_status = match status {
        "checking" | "unchecked" => status,
        _ if has_conflicts => "cannot_be_merged",
        _ => "can_be_merged",
    };
    json!({
        "id": merge_request.id,
        "iid": iid,
        "project_id": project.id,
        "title": merge_request.title,
        "description": merge_request.description,
        "state": merge_request.state,
        "created_at": time(merge_request.created_at),
        "updated_at": time(merge_request.updated_at),
        "merged_at": merged.map(|merged| time(merged.at)),
        "merged_by": merged_by,
        "merge_user": merged_by,
        "closed_at": closed.then(|| time(merge_request.updated_at)),
        "closed_by": closed.then(|| author.clone()),
        "target_branch": DEFAULT_BRANCH,
        "source_branch": merge_request.source_branch,
        "source_project_id": project.id,
        "target_project_id": project.id,
        "upvotes": 0,
        "downvotes": 0,
        "assignee": author.clone(),
        "assignees": [author.clone()],
        "author": author,
        "reviewers": [],
        "labels": [],
        "milestone": null,
        "draft": merge_request.draft,
        "work_in_progress": merge_request.draft,
        "imported": false,
        "imported_from": "none",
        "merge_when_pipeline_succeeds": false,
        "merge_status": merge_status,
        "detailed_merge_status": status,
        "merge_error": merge_request.merge_error,
        "has_conflicts": has_conflicts,
        "sha": refs.head,
        "merge_commit_sha": merged.and_then(|merged| merged.merge_commit.as_ref()),
        "squash_commit_sha": merged.and_then(|merged| merged.squash_commit.as_ref()),
        "squash": merge_request.squash(project),
        "squash_on_merge": merge_request.squash_on_merge(project),
        "discussion_locked": merge_request.locked.then_some(true),
        "should_remove_source_branch": merge_request.remove_source_branch,
        "force_remove_source_branch": project.merging.remove_source_branch_after_merge,
        "reference": format!("!{iid}"),
        "references": {
            "short": format!("!{iid}"),
            "relative": format!("!{iid}"),
            "full": format!("{}!{iid}", project.path),
        },
        "web_url": format!("{url}/{}/-/merge_requests/{iid}", project.path),
        "user_notes_count": merge_request
            .discussions
            .iter()
            .flat_map(|discussion| &discussion.notes)
            .filter(|note| note.kind != Kind::System)
            .count(),
        "blocking_discussions_resolved": merge_request.discussions_resolved(),
        "changes_count": merge_request.latest().files.len().to_string(),
        "diff_refs": refs,
        "head_pipeline": merge_request.head_pipeline_json(project, url),
        "subscribed": user == Some(merge_request.author),
        "first_contribution": false,
        "user": { "can_merge": project.can_merge(user) },
    })
}
