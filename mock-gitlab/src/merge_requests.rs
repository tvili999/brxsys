//! Merge requests: who can see them, and `GET` of one.

use axum::{
    Json, Router,
    extract::{Path, State},
    routing::get,
};
use serde_json::{Value, json};

use crate::{
    Shared,
    auth::Caller,
    discussions::Kind,
    error::{ApiError, ApiResult},
    model::{DEVELOPER, Gitlab, MergeRequest, Project, sha, time},
};

pub const PATH: &str = "/projects/{project}/merge_requests/{iid}";

pub fn router() -> Router<Shared> {
    Router::new()
        .route(PATH, get(merge_request))
        .route("/projects/{project}", get(project))
}

impl Project {
    pub fn level(&self, user: Option<u64>) -> u8 {
        self.members
            .iter()
            .find(|(member, _)| Some(*member) == user)
            .map_or(0, |(_, level)| *level)
    }

    fn visible_to(&self, user: Option<u64>) -> bool {
        self.public || self.level(user) > 0
    }
}

/// Finds a merge request the way a path names it: the project by its id or its path. One the user
/// can't see is answered as if it weren't there.
pub fn find(gitlab: &Gitlab, user: Option<u64>, project: &str, iid: &str) -> ApiResult<usize> {
    locate(gitlab, project, iid, |project| project.visible_to(user))
}

fn find_project<'a>(
    gitlab: &'a Gitlab,
    project: &str,
    visible: impl Fn(&Project) -> bool,
) -> ApiResult<&'a Project> {
    gitlab
        .projects
        .iter()
        .find(|it| it.path.eq_ignore_ascii_case(project) || it.id.to_string() == project)
        .filter(|it| visible(it))
        .ok_or_else(|| ApiError::not_found("Project"))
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

/// What a client needs to know what the user may do.
async fn project(
    State(mock): State<Shared>,
    caller: Caller,
    Path(project): Path<String>,
) -> ApiResult<Json<Value>> {
    let user = caller.reader()?;
    let gitlab = mock.gitlab();
    let project = find_project(&gitlab, &project, |project| project.visible_to(user))?;
    let level = project.level(user);
    let name = project.path.rsplit('/').next();
    Ok(Json(json!({
        "id": project.id,
        "name": name,
        "path": name,
        "path_with_namespace": project.path,
        "web_url": format!("{}/{}", mock.url.base, project.path),
        "visibility": if project.public { "public" } else { "private" },
        "archived": false,
        "permissions": {
            "project_access": (level > 0).then(|| json!({ "access_level": level })),
            "group_access": null,
        },
    })))
}

async fn merge_request(
    State(mock): State<Shared>,
    caller: Caller,
    Path((project, iid)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let user = caller.reader()?;
    let gitlab = mock.gitlab();
    let at = find(&gitlab, user, &project, &iid)?;
    Ok(Json(merge_request_json(
        &gitlab,
        &gitlab.merge_requests[at],
        user,
        &mock.url.base,
    )))
}

fn merge_request_json(
    gitlab: &Gitlab,
    merge_request: &MergeRequest,
    user: Option<u64>,
    url: &str,
) -> Value {
    let project = gitlab.project(merge_request.project);
    let iid = merge_request.iid;
    let author = gitlab.user_json(merge_request.author, url);
    let refs = &merge_request.latest().refs;
    let merged = merge_request.state == "merged";
    let ended = |state| (merge_request.state == state).then(|| time(merge_request.updated_at));
    let status = if merge_request.state != "opened" {
        "not_open"
    } else if merge_request.draft {
        "draft_status"
    } else {
        "mergeable"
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
        "merged_at": ended("merged"),
        "merge_user": merged.then(|| author.clone()),
        "closed_at": ended("closed"),
        "closed_by": (merge_request.state == "closed").then(|| author.clone()),
        "target_branch": "main",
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
        "merge_status": "can_be_merged",
        "detailed_merge_status": status,
        "merge_error": null,
        "has_conflicts": false,
        "sha": refs.head,
        "merge_commit_sha": merged.then(|| sha(&format!("merge of {}", merge_request.id))),
        "squash_commit_sha": null,
        "squash": false,
        "discussion_locked": merge_request.locked.then_some(true),
        "should_remove_source_branch": null,
        "force_remove_source_branch": true,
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
        "blocking_discussions_resolved": merge_request
            .discussions
            .iter()
            .all(|discussion| !discussion.resolvable() || discussion.resolved()),
        "changes_count": merge_request.latest().files.len().to_string(),
        "diff_refs": refs,
        "head_pipeline": null,
        "subscribed": user == Some(merge_request.author),
        "first_contribution": false,
        "user": { "can_merge": project.level(user) >= DEVELOPER },
    })
}
