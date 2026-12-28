//! The mock's page, and what it reads.

use axum::{
    Json, Router,
    extract::State,
    http::{HeaderName, StatusCode, Uri, header},
    response::{Html, IntoResponse, Redirect, Response},
    routing::get,
};
use serde_json::{Value, json};

use crate::{
    Shared,
    model::{Gitlab, MergeRequest, Token},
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
        .route("/page.css", text("text/css", include_str!("page/page.css")))
        .fallback(other)
}

/// Read by the page, under `/mock`.
pub fn api() -> Router<Shared> {
    Router::new().route("/state", get(state))
}

pub async fn page(State(mock): State<Shared>) -> impl IntoResponse {
    let html = include_str!("page/page.html").replace("{base}", &format!("{}/", mock.url.path));
    let policy = HeaderName::from_static("content-security-policy");
    ([(policy, POLICY)], Html(html))
}

/// GitLab's address for making a token leads to the page, which lists them.
async fn other(State(mock): State<Shared>, uri: Uri) -> Response {
    let base = &mock.url.path;
    let path = uri.path().trim_matches('/');
    if path == "-/user_settings/personal_access_tokens" {
        return Redirect::to(&format!("{base}/#/users")).into_response();
    }
    (StatusCode::NOT_FOUND, "The mock GitLab has no such page.\n").into_response()
}

async fn state(State(mock): State<Shared>) -> Json<Value> {
    let gitlab = mock.gitlab();
    let users = gitlab.users.iter().map(|user| {
        let tokens = gitlab.tokens.iter().filter(|token| token.user == user.id);
        json!({
            "username": user.username,
            "name": user.name,
            "tokens": tokens.map(token_json).collect::<Vec<_>>(),
        })
    });
    let projects = gitlab.projects.iter().map(|project| {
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
        "author": gitlab.user(merge_request.author).username,
        "files": merge_request.latest().files.len(),
        "versions": merge_request.versions.len(),
        "threads": threads.clone().count(),
        "open_threads": threads.filter(|it| !it.resolved()).count(),
    })
}
