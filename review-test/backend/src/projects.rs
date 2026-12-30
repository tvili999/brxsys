use std::time::Duration;

use axum::{Json, Router, http::StatusCode, routing::get};
use brxsys_review_provider_api::{PROJECT_PATH, PROJECTS_PATH, Project, Projects, State};
use serde::Deserialize;

use crate::{
    api::{Query, Refusal},
    samples::{self, ADDRESS, HOST},
    user::User,
};

pub const BOARD: &str = "example/board";
const SLOW: &str = "example/slow";
const RENAMED: (&str, &str) = ("example/old-tools", "example/tools");

pub fn router<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route(PROJECTS_PATH, get(list))
        .route(PROJECT_PATH, get(one))
}

fn all() -> Vec<Project> {
    let project = |path: &str, name: &str, active_at: &str| Project {
        name: name.into(),
        group: path.rsplit_once('/').map_or("", |(group, _)| group).into(),
        url: format!("{ADDRESS}{path}"),
        active_at: Some(active_at.into()),
        open_reviews: None,
    };
    vec![
        project(BOARD, "board", "2026-12-20T09:30:00Z"),
        project(
            "friends",
            "<b>Friends</b> & \"others\"",
            "2026-11-02T16:00:00Z",
        ),
        project(RENAMED.1, "tools", "2026-10-11T08:15:00Z"),
        project(SLOW, "slow", "2026-01-05T12:00:00Z"),
    ]
}

#[derive(Deserialize)]
struct Listed {
    host: String,
    #[serde(default)]
    search: String,
}

async fn list(_user: User, Query(listed): Query<Listed>) -> Result<Json<Projects>, Refusal> {
    if listed.host != ADDRESS {
        let error = format!("Only {HOST} has projects here.");
        return Err(Refusal::new(StatusCode::BAD_REQUEST, error));
    }
    let search = listed.search.trim().to_lowercase();
    let fits = |project: &Project| {
        let place = format!("{}/{}", project.group, project.name);
        place.to_lowercase().contains(&search)
    };
    Ok(Json(Projects {
        projects: all().into_iter().filter(fits).collect(),
        more: false,
    }))
}

#[derive(Deserialize)]
struct Asked {
    url: String,
}

async fn one(_user: User, Query(asked): Query<Asked>) -> Result<Json<Project>, Refusal> {
    let project = find(&asked.url).await?;
    let is_board = project.url == format!("{ADDRESS}{BOARD}");
    let open_reviews = if is_board { count_open() } else { 0 };
    Ok(Json(Project {
        open_reviews: Some(open_reviews),
        ..project
    }))
}

pub async fn find(address: &str) -> Result<Project, Refusal> {
    let path = address.strip_prefix(ADDRESS).ok_or_else(|| {
        let error = format!("That isn’t the address of a project at {HOST}.");
        Refusal::new(StatusCode::BAD_REQUEST, error)
    })?;
    let path = path.trim_end_matches('/');
    let path = if path == RENAMED.0 { RENAMED.1 } else { path };
    let url = format!("{ADDRESS}{path}");
    let project = all()
        .into_iter()
        .find(|project| project.url == url)
        .ok_or_else(|| {
            let error = format!("{HOST} has no project {path} that you can see.");
            Refusal::new(StatusCode::NOT_FOUND, error)
        })?;
    if path == SLOW {
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
    Ok(project)
}

fn count_open() -> u32 {
    let is_open = |state| matches!(state, State::Open | State::Draft);
    let samples = samples::all();
    let open = samples.iter().filter(|it| is_open(it.review().state));
    open.count() as u32
}
