use axum::{
    Json, Router,
    extract::{Path, Request, State, rejection::JsonRejection},
    http::{Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Redirect, Response},
    routing::{post, put},
};
use chrono::{Duration, Utc};
use serde::Deserialize;

use crate::{
    Shared,
    error::{ApiError, ApiResult},
    merging::MergeSettings,
    model::{DEVELOPER, Project},
    projects::find_project,
    repository::Repository,
};

const MOST_ADDED: u64 = 5000;
const FIRST_ADDED: u64 = 10_001;

pub fn router() -> Router<Shared> {
    Router::new()
        .route("/projects", post(add))
        .route("/projects/{project}", put(rename))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Adding {
    count: u64,
}

async fn add(
    State(mock): State<Shared>,
    adding: Result<Json<Adding>, JsonRejection>,
) -> ApiResult<StatusCode> {
    let Json(Adding { count }) = adding.map_err(|error| ApiError::invalid(&error.body_text()))?;
    if !(1..=MOST_ADDED).contains(&count) {
        return Err(ApiError::invalid("count must be from 1 to 5000"));
    }
    let mut gitlab = mock.gitlab();
    let everyone: Vec<(u64, u8)> = gitlab
        .users
        .iter()
        .map(|user| (user.id, DEVELOPER))
        .collect();
    let last = gitlab.projects.iter().map(|it| it.id).max();
    let first = last.map_or(FIRST_ADDED, |last| FIRST_ADDED.max(last + 1));
    let added = (first..first + count).map(|id| Project {
        id,
        path: format!("example/many/project-{:04}", id - FIRST_ADDED + 1),
        former_paths: vec![],
        public: false,
        members: everyone.clone(),
        description: "One of many",
        created_at: Utc::now() - Duration::days(300) - Duration::minutes(id as i64),
        repository: Repository::new(id),
        merging: MergeSettings::default(),
    });
    gitlab.projects.extend(added);
    gitlab.revision += 1;
    Ok(StatusCode::CREATED)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Renaming {
    path: String,
}

async fn rename(
    State(mock): State<Shared>,
    Path(project): Path<String>,
    renaming: Result<Json<Renaming>, JsonRejection>,
) -> ApiResult<StatusCode> {
    let Json(Renaming { path }) =
        renaming.map_err(|error| ApiError::invalid(&error.body_text()))?;
    let is_name = |part: &str| {
        let allowed = |letter: char| letter.is_ascii_alphanumeric() || "_-.".contains(letter);
        !part.is_empty() && part.chars().all(allowed)
    };
    if !path.contains('/') || !path.split('/').all(is_name) {
        return Err(ApiError::invalid("path must be a group and a name"));
    }
    let mut gitlab = mock.gitlab();
    let id = find_project(&gitlab, &project, |_| true)?.id;
    if find_project(&gitlab, &path, |it| it.id != id).is_ok() {
        return Err(ApiError::invalid("path has already been taken"));
    }
    for project in &mut gitlab.projects {
        project.former_paths.retain(|former| *former != path);
        if project.id == id && project.path != path {
            let former = std::mem::replace(&mut project.path, path.clone());
            project.former_paths.push(former);
        }
    }
    gitlab.revision += 1;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn redirect_former_paths(
    State(mock): State<Shared>,
    request: Request,
    next: Next,
) -> Response {
    let Some(place) = new_place(&mock, request.uri().path()) else {
        return next.run(request).await;
    };
    if request.method() != Method::GET {
        return ApiError::method_not_allowed().into_response();
    }
    let query = request.uri().query();
    let query = query.map_or(String::new(), |query| format!("?{query}"));
    Redirect::to(&format!("{}/api/v4{place}{query}", mock.url.base)).into_response()
}

fn new_place(mock: &Shared, path: &str) -> Option<String> {
    let rest = path.strip_prefix("/projects/")?;
    let (project, rest) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let project = project.replace("%2F", "/").replace("%2f", "/");
    let gitlab = mock.gitlab();
    let mut projects = gitlab.projects.iter();
    let moved = projects.find(|it| it.former_paths.contains(&project))?;
    Some(format!("/projects/{}{rest}", moved.id))
}
