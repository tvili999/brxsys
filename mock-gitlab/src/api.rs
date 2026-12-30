//! GitLab's REST API v4, the part a merge request's viewer needs.

use axum::{Json, Router, extract::State, middleware, routing::get};
use serde_json::{Value, json};

use crate::{
    Shared, accepting,
    auth::Caller,
    changing_projects, commits, discussions,
    error::{ApiError, ApiResult},
    merge_requests,
    model::time,
    projects, rebasing, refs, traffic, versions,
};

pub fn router(mock: Shared) -> Router<Shared> {
    Router::new()
        .route("/version", get(version))
        .route("/user", get(user))
        .route("/personal_access_tokens/self", get(own_token))
        .merge(projects::router())
        .merge(commits::router())
        .merge(refs::router())
        .merge(merge_requests::router())
        .merge(accepting::router())
        .merge(rebasing::router())
        .merge(versions::router())
        .merge(discussions::router())
        .fallback(async || ApiError::no_route())
        .method_not_allowed_fallback(async || ApiError::method_not_allowed())
        .layer(middleware::from_fn_with_state(
            mock.clone(),
            changing_projects::redirect_former_paths,
        ))
        .layer(middleware::from_fn_with_state(
            mock.clone(),
            traffic::middleware,
        ))
        .with_state(mock)
}

async fn version(caller: Caller) -> ApiResult<Json<Value>> {
    caller.itself()?;
    Ok(Json(
        json!({ "version": "19.7.0-ee", "revision": "0123456789a" }),
    ))
}

async fn user(State(mock): State<Shared>, caller: Caller) -> ApiResult<Json<Value>> {
    let id = caller.itself()?;
    let gitlab = mock.gitlab();
    let user = gitlab.user(id);
    let email = format!("{}@example.com", user.username);
    let mut body = gitlab.user_json(id, &mock.url.base);
    let more = json!({
        "created_at": time(user.created_at),
        "bio": "",
        "location": "",
        "organization": "",
        "job_title": "",
        "bot": false,
        "email": email,
        "commit_email": email,
        "theme_id": 1,
        "color_scheme_id": 1,
        "projects_limit": 100000,
        "identities": [],
        "can_create_group": true,
        "can_create_project": true,
        "two_factor_enabled": false,
        "external": false,
        "private_profile": false,
    });
    if let (Value::Object(body), Value::Object(more)) = (&mut body, more) {
        body.extend(more);
    }
    Ok(Json(body))
}

/// The token of the request itself: how a client learns when it expires.
async fn own_token(State(mock): State<Shared>, caller: Caller) -> ApiResult<Json<Value>> {
    let id = caller.token()?.id;
    let gitlab = mock.gitlab();
    let token = gitlab
        .tokens
        .iter()
        .find(|token| token.id == id)
        .ok_or_else(ApiError::unauthorized)?;
    Ok(Json(json!({
        "id": token.id,
        "name": token.name,
        "description": null,
        "revoked": token.revoked,
        "created_at": time(token.created_at),
        "scopes": token.scopes,
        "user_id": token.user,
        "last_used_at": null,
        "active": true,
        "expires_at": token.expires_at.to_string(),
    })))
}
