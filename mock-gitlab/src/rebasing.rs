use std::time::{Duration, Instant};

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::put,
};
use chrono::Utc;
use serde_json::{Value, json};

use crate::{
    Shared,
    auth::Caller,
    error::{ApiError, ApiResult},
    merge_requests::{PATH, find},
    model::{DEVELOPER, DiffRefs, Gitlab},
    push::{Next, add_version},
    repository::{Commit, DEFAULT_BRANCH, Signature},
};

const TAKES: Duration = Duration::from_secs(1);
const FAILED: &str = "Rebase failed: Rebase locally, resolve all conflicts, then push the branch.";
const NOT_STARTED: &str = "Failed to enqueue the rebase operation, possibly due to a \
                           long-lived transaction. Try again later.";

#[derive(Clone, Copy, PartialEq)]
pub struct Rebase {
    by: u64,
    started: Instant,
}

pub fn router() -> Router<Shared> {
    Router::new().route(&format!("{PATH}/rebase"), put(rebase))
}

async fn rebase(
    State(mock): State<Shared>,
    caller: Caller,
    Path((project, iid)): Path<(String, String)>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let user = caller.writer()?;
    let mut gitlab = mock.gitlab();
    let at = find(&gitlab, Some(user), &project, &iid)?;
    let merge_request = &gitlab.merge_requests[at];
    let project = gitlab.project(merge_request.project);
    let branches = &project.repository.branches;
    if !branches.contains_key(&merge_request.source_branch) {
        return Err(ApiError::forbidden_as("Source branch does not exist"));
    }
    if project.level(Some(user)) < DEVELOPER {
        return Err(ApiError::forbidden_as("Cannot push to source branch"));
    }
    if merge_request.state != "opened" || merge_request.rebase.is_some() {
        return Err(ApiError::conflict(NOT_STARTED));
    }
    let started = Rebase {
        by: user,
        started: Instant::now(),
    };
    let merge_request = &mut gitlab.merge_requests[at];
    merge_request.rebase = Some(started);
    merge_request.merge_error = None;
    tokio::spawn(finish_later(mock.clone(), started));
    let answer = json!({ "rebase_in_progress": true });
    Ok((StatusCode::ACCEPTED, Json(answer)))
}

async fn finish_later(mock: Shared, rebase: Rebase) {
    tokio::time::sleep(TAKES).await;
    let mut gitlab = mock.gitlab();
    let mut merge_requests = gitlab.merge_requests.iter();
    let Some(at) = merge_requests.position(|it| it.rebase == Some(rebase)) else {
        return;
    };
    let result = finish(&mut gitlab, at, rebase.by);
    let merge_request = &mut gitlab.merge_requests[at];
    merge_request.rebase = None;
    merge_request.merge_error = result.err();
    gitlab.revision += 1;
}

fn finish(gitlab: &mut Gitlab, at: usize, by: u64) -> Result<(), &'static str> {
    let merge_request = &gitlab.merge_requests[at];
    if merge_request.made_to_conflict {
        return Err(FAILED);
    }
    let behind = gitlab.commits_behind(merge_request);
    if behind == 0 {
        return Ok(());
    }
    let version = merge_request.latest();
    let project = gitlab.project(merge_request.project);
    let repository = &project.repository;
    let target = repository.branches[DEFAULT_BRANCH].clone();
    let files = repository.changes_onto(&target, &version.files);
    let mut commits = repository.commits_between(&version.refs.base, &version.refs.head);
    commits.reverse();
    let commits = repository.commits_onto(&target, &commits);
    let (files, commits) = files.zip(commits).ok_or(FAILED)?;

    let branch = merge_request.source_branch.clone();
    let committer = gitlab.user(by).person();
    let project = project.id;
    let added = counted(behind + commits.len());
    let behind = counted(behind);
    let mut items = format!("<li>{behind} from branch <code>{DEFAULT_BRANCH}</code></li>");
    let repository = gitlab.repository_mut(project);
    repository.branches.insert(branch.clone(), target.clone());
    for Commit {
        message,
        signature,
        changes_to_first_parent,
        ..
    } in commits
    {
        let signature = Signature {
            committer: committer.clone(),
            committed_at: Utc::now(),
            ..signature
        };
        let id = repository.commit_to(&branch, &message, signature, changes_to_first_parent);
        let title = message.lines().next().unwrap_or_default();
        items += &format!("<li>{} - {title}</li>", &id[..8]);
    }
    let refs = DiffRefs {
        base: target.clone(),
        start: target,
        head: repository.branches[&branch].clone(),
    };
    let added = format!("added {added}\n\n<ul>{items}</ul>");
    add_version(
        gitlab,
        at,
        Next {
            by,
            refs,
            files,
            added,
        },
    );
    Ok(())
}

fn counted(commits: usize) -> String {
    match commits {
        1 => "1 commit".to_owned(),
        _ => format!("{commits} commits"),
    }
}
