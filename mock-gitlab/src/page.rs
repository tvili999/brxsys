//! The mock's page, and what it reads.

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderName, StatusCode, Uri, header},
    response::{Html, IntoResponse, Redirect, Response},
    routing::get,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    Mock, Shared,
    diff::{self, Content, File, Kind, Line},
    discussions::discussion_json,
    error::{ApiError, ApiResult},
    merge_requests::{PATH, locate},
    model::{Gitlab, MergeRequest, Project, Token, Version, time},
};

/// The page shows what others sent, so nothing but its own script may run.
const POLICY: &str = "default-src 'self'; img-src data:; frame-ancestors 'none'";

pub fn router() -> Router<Shared> {
    let text = |kind: &'static str, text: &'static str| {
        get(move || async move { ([(header::CONTENT_TYPE, kind)], text) })
    };
    let script = |code| text("text/javascript", code);
    Router::new()
        .route("/", get(page))
        .route("/page.js", script(include_str!("page/page.js")))
        .route("/dom.js", script(include_str!("page/dom.js")))
        .route(
            "/merge-request.js",
            script(include_str!("page/merge-request.js")),
        )
        .route("/merging.js", script(include_str!("page/merging.js")))
        .route("/failures.js", script(include_str!("page/failures.js")))
        .route("/requests.js", script(include_str!("page/requests.js")))
        .route("/page.css", text("text/css", include_str!("page/page.css")))
        .fallback(other)
}

/// Read by the page, under `/mock`.
pub fn api() -> Router<Shared> {
    Router::new()
        .route("/state", get(state))
        .route(PATH, get(merge_request))
}

pub async fn page(State(mock): State<Shared>) -> impl IntoResponse {
    let html = include_str!("page/page.html").replace("{base}", &format!("{}/", mock.url.path));
    let policy = HeaderName::from_static("content-security-policy");
    ([(policy, POLICY)], Html(html))
}

/// The addresses in the API's answers lead to the page.
async fn other(State(mock): State<Shared>, uri: Uri) -> Response {
    let base = &mock.url.path;
    let path = uri.path().trim_matches('/');
    if path == "-/user_settings/personal_access_tokens" {
        return Redirect::to(&format!("{base}/#/users")).into_response();
    }
    if let Some((project, rest)) = path.split_once("/-/merge_requests/") {
        let iid = rest.split('/').next().unwrap_or_default();
        let project = project.replace('/', "%2F");
        return Redirect::to(&format!("{base}/#/mr/{project}/{iid}")).into_response();
    }
    if let Some((_, pipeline)) = path.split_once("/-/pipelines/") {
        let gitlab = mock.gitlab();
        if let Some(merge_request) = gitlab.merge_request_of_pipeline(pipeline) {
            let project = &gitlab.project(merge_request.project).path;
            let project = project.replace('/', "%2F");
            let iid = merge_request.iid;
            return Redirect::to(&format!("{base}/#/mr/{project}/{iid}")).into_response();
        }
    }
    if leads_to_a_project(&mock, path) {
        return Redirect::to(&format!("{base}/#/")).into_response();
    }
    (StatusCode::NOT_FOUND, "The mock GitLab has no such page.\n").into_response()
}

fn leads_to_a_project(mock: &Mock, path: &str) -> bool {
    let project = path.split_once("/-/").map_or(path, |(project, _)| project);
    let gitlab = mock.gitlab();
    gitlab.projects.iter().any(|it| it.path == project)
}

async fn state(State(mock): State<Shared>) -> Json<Value> {
    let (failing, requests) = {
        let traffic = mock.traffic();
        (traffic.failures.len(), traffic.changes)
    };
    let gitlab = mock.gitlab();
    let users = gitlab.users.iter().map(|user| {
        let tokens = gitlab.tokens.iter().filter(|token| token.user == user.id);
        json!({
            "username": user.username,
            "name": user.name,
            "tokens": tokens.map(token_json).collect::<Vec<_>>(),
        })
    });
    let is_empty = |id| !gitlab.merge_requests.iter().any(|it| it.project == id);
    let mut projects: Vec<&Project> = gitlab.projects.iter().collect();
    projects.sort_by_key(|project| is_empty(project.id));
    let projects = projects.into_iter().map(|project| {
        let all = gitlab.merge_requests.iter();
        let merge_requests = all.filter(|it| it.project == project.id);
        let members = project.members.iter().map(|(user, _)| gitlab.user(*user));
        json!({
            "path": project.path,
            "public": project.public,
            "members": members.map(|user| user.username).collect::<Vec<_>>(),
            "merge_requests": merge_requests
                .map(|it| summary_json(&gitlab, it))
                .collect::<Vec<_>>(),
        })
    });
    Json(json!({
        "url": mock.url.base,
        "revision": gitlab.revision,
        "failing": failing,
        "requests": requests,
        "users": users.collect::<Vec<_>>(),
        "projects": projects.collect::<Vec<_>>(),
    }))
}

fn token_json(token: &Token) -> Value {
    json!({
        "value": token.value,
        "scopes": token.scopes,
        "expires_at": token.expires_at.to_string(),
        "state": match (token.revoked, token.expired()) {
            (true, _) => "revoked",
            (_, true) => "expired",
            _ => "active",
        },
    })
}

fn summary_json(gitlab: &Gitlab, merge_request: &MergeRequest) -> Value {
    let discussions = &merge_request.discussions;
    let threads = discussions.iter().filter(|it| it.resolvable());
    json!({
        "iid": merge_request.iid,
        "title": merge_request.title,
        "state": merge_request.state,
        "merge_status": gitlab.detailed_merge_status(merge_request),
        "author": gitlab.user(merge_request.author).username,
        "files": merge_request.latest().files.len(),
        "versions": merge_request.versions.len(),
        "threads": threads.clone().count(),
        "open_threads": threads.filter(|it| !it.resolved()).count(),
    })
}

#[derive(Deserialize)]
struct Shown {
    /// A version's id, or the newest one.
    version: Option<u64>,
}

async fn merge_request(
    State(mock): State<Shared>,
    Path((project, iid)): Path<(String, String)>,
    Query(shown): Query<Shown>,
) -> ApiResult<Json<Value>> {
    let gitlab = mock.gitlab();
    let merge_request = &gitlab.merge_requests[locate(&gitlab, &project, &iid, |_| true)?];
    let mut versions = merge_request.versions.iter();
    let version = match shown.version {
        None => merge_request.latest(),
        Some(id) => versions
            .find(|version| version.id == id)
            .ok_or_else(ApiError::no_record)?,
    };
    let discussions = merge_request.discussions.iter().map(|discussion| {
        let mut body = discussion_json(&gitlab, merge_request, discussion, &mock.url.base);
        let position = discussion.notes[0].position.as_ref();
        let mut versions = merge_request.versions.iter();
        let on = position.and_then(|it| versions.find(|version| version.refs == it.refs));
        body["version_id"] = json!(on.map(|version| version.id));
        body
    });
    let mut body = summary_json(&gitlab, merge_request);
    body["pipeline"] = json!(merge_request.pipeline_status());
    body["conflicts"] = gitlab.has_conflicts(merge_request).into();
    body["rebasing"] = merge_request.rebase.is_some().into();
    body["merge_error"] = json!(merge_request.merge_error);
    body["made_to_conflict"] = merge_request.made_to_conflict.into();
    body["made_merge_status"] = json!(merge_request.made_merge_status);
    body["merged_by"] = json!(
        merge_request
            .merged
            .as_ref()
            .map(|it| gitlab.user(it.by).username)
    );
    body["project"] = gitlab.project(merge_request.project).path.clone().into();
    body["description"] = merge_request.description.into();
    body["shown_version"] = version.id.into();
    body["all_versions"] = merge_request.versions.iter().map(version_json).collect();
    body["discussions"] = discussions.collect();
    let files = version.files.iter();
    body["changes"] = files
        .map(|file| file_json(merge_request, version, file))
        .collect();
    Ok(Json(body))
}

fn version_json(version: &Version) -> Value {
    json!({
        "id": version.id,
        "head": version.refs.head,
        "created_at": time(version.created_at),
    })
}

/// A file with the lines to show: its diff, and where there are comments.
fn file_json(merge_request: &MergeRequest, version: &Version, file: &File) -> Value {
    let discussions = merge_request.discussions.iter();
    let commented: Vec<usize> = discussions
        .filter_map(|discussion| discussion.notes[0].position.as_ref())
        .filter(|position| position.refs == version.refs)
        .flat_map(|position| position.lines_in(file))
        .collect();
    let in_diff = file.content == Content::Text;
    let hunks = diff::hunks_with(&file.lines, |at| {
        commented.contains(&at) || (in_diff && file.lines[at].kind != Kind::Unchanged)
    });
    let hunks = hunks.into_iter().map(|hunk| &file.lines[hunk]);
    json!({
        "old_path": file.old_path,
        "new_path": file.new_path,
        "added": file.old.is_none(),
        "deleted": file.new.is_none(),
        "generated": file.generated,
        "left_out": match file.content {
            Content::Text => None,
            Content::Binary => Some("binary"),
            Content::TooLarge => Some("too_large"),
            Content::Collapsed => Some("collapsed"),
        },
        "hunks": hunks
            .map(|hunk| json!({
                "header": diff::hunk_header(hunk),
                "lines": hunk.iter().map(line_json).collect::<Vec<_>>(),
            }))
            .collect::<Vec<_>>(),
    })
}

fn line_json(line: &Line) -> Value {
    json!([
        line.old_line(),
        line.new_line(),
        line.text.trim_end_matches('\n')
    ])
}
