use axum::{
    Json, Router,
    extract::{Path, State},
    routing::put,
};
use chrono::Utc;
use serde_json::Value;

use crate::{
    Shared,
    auth::Caller,
    error::{ApiError, ApiResult},
    merge_requests::{PATH, find, merge_request_json},
    merging::Method,
    model::{Gitlab, Merged, Version},
    params::Params,
    repository::{DEFAULT_BRANCH, Signature},
};

pub fn router() -> Router<Shared> {
    Router::new().route(&format!("{PATH}/merge"), put(merge))
}

struct Choices {
    squash: Option<bool>,
    remove_source_branch: Option<bool>,
}

async fn merge(
    State(mock): State<Shared>,
    caller: Caller,
    Path((project, iid)): Path<(String, String)>,
    params: Params,
) -> ApiResult<Json<Value>> {
    let user = caller.writer()?;
    let choices = Choices {
        squash: params.flag("squash")?,
        remove_source_branch: params.flag("should_remove_source_branch")?,
    };
    let shown_head = params.text("sha")?;

    let mut gitlab = mock.gitlab();
    let at = find(&gitlab, Some(user), &project, &iid)?;
    let merge_request = &gitlab.merge_requests[at];
    if !gitlab.project(merge_request.project).can_merge(Some(user)) {
        return Err(ApiError::unauthorized());
    }
    if gitlab.detailed_merge_status(merge_request) != "mergeable" {
        return Err(ApiError::not_mergeable());
    }
    let head = &merge_request.latest().refs.head;
    if shown_head.is_some_and(|shown| shown != *head) {
        return Err(ApiError::conflict(&format!(
            "SHA does not match HEAD of source branch: {head}"
        )));
    }
    accept(&mut gitlab, at, user, choices)?;
    let merge_request = &gitlab.merge_requests[at];
    Ok(Json(merge_request_json(
        &gitlab,
        merge_request,
        Some(user),
        &mock.url.base,
    )))
}

fn accept(gitlab: &mut Gitlab, at: usize, by: u64, choices: Choices) -> ApiResult<()> {
    let merge_request = &gitlab.merge_requests[at];
    let project = gitlab.project(merge_request.project);
    let by_default = project.merging.remove_source_branch_after_merge;
    let (project, source_branch) = (project.id, merge_request.source_branch.clone());

    let merge_request = &mut gitlab.merge_requests[at];
    merge_request.squash = choices.squash.or(merge_request.squash);
    merge_request.remove_source_branch = choices.remove_source_branch;
    let merged = move_target(gitlab, at, by)?;
    if choices.remove_source_branch.unwrap_or(by_default) {
        let branches = &mut gitlab.repository_mut(project).branches;
        branches.remove(&source_branch);
    }
    let merge_request = &mut gitlab.merge_requests[at];
    merge_request.state = "merged";
    merge_request.rebase = None;
    merge_request.merge_error = None;
    merge_request.updated_at = merged.at;
    merge_request.merged = Some(merged);
    Ok(())
}

fn move_target(gitlab: &mut Gitlab, at: usize, by: u64) -> ApiResult<Merged> {
    let now = Utc::now();
    let merge_request = &gitlab.merge_requests[at];
    let project = gitlab.project(merge_request.project);
    let repository = &project.repository;
    let target = repository.branches[DEFAULT_BRANCH].clone();
    let version = merge_request.latest();
    let changes_of_merge = repository
        .changes_onto(&target, &version.files)
        .ok_or_else(ApiError::cannot_be_merged)?;
    let message = merge_request.merge_message(&project.path);
    let merger = Signature::by(gitlab.user(by).person(), now);
    let method = project.merging.method;
    let project = project.id;

    let squash = squash(gitlab, at, &merger);
    let source = squash.clone().unwrap_or_else(|| {
        let version = gitlab.merge_requests[at].latest();
        version.refs.head.clone()
    });
    let repository = gitlab.repository_mut(project);
    let merge_commit = match method {
        Method::Ff => None,
        Method::Merge | Method::RebaseMerge => {
            let parents = vec![target, source.clone()];
            Some(repository.add_unreferenced(parents, &message, merger, changes_of_merge))
        }
    };
    let tip = merge_commit.clone().unwrap_or(source);
    let branches = &mut repository.branches;
    branches.insert(DEFAULT_BRANCH.to_owned(), tip);
    Ok(Merged {
        by,
        at: now,
        merge_commit,
        squash_commit: squash,
    })
}

fn squash(gitlab: &mut Gitlab, at: usize, merger: &Signature) -> Option<String> {
    let merge_request = &gitlab.merge_requests[at];
    let project = gitlab.project(merge_request.project);
    if !merge_request.squash_on_merge(project) {
        return None;
    }
    let Version { refs, files, .. } = merge_request.latest();
    let commits = project.repository.commits_between(&refs.base, &refs.head);
    if commits.len() == 1 {
        return Some(refs.head.clone());
    }
    let signature = Signature {
        author: gitlab.user(merge_request.author).person(),
        ..merger.clone()
    };
    let (parent, files) = (refs.base.clone(), files.clone());
    let (project, title) = (project.id, merge_request.title.clone());
    let repository = gitlab.repository_mut(project);
    Some(repository.add_unreferenced(vec![parent], &title, signature, files))
}
