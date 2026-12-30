use axum::{Json, Router, extract::State, http::StatusCode, routing::get};
use brxsys_review_provider_api::{PROJECT_PATH, PROJECTS_PATH, Project, Projects};
use serde::Deserialize;

use crate::{
    AppState, address,
    error::{Query, Refusal},
    gitlab::{Failure, Session},
    reviews::{connect, refusal, server_of},
    user::User,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route(PROJECTS_PATH, get(list))
        .route(PROJECT_PATH, get(one))
}

#[derive(Deserialize)]
struct Listed {
    host: String,
    #[serde(default)]
    search: String,
}

async fn list(
    user: User,
    State(state): State<AppState>,
    Query(listed): Query<Listed>,
) -> Result<Json<Projects>, Refusal> {
    let server = server_of(&state, &listed.host).await?;
    let session = connect(user, &state, &server).await?;
    search(&session, listed.search.trim(), &server.address)
        .await
        .map(Json)
        .map_err(|failure| refusal(&server, &failure))
}

async fn search(session: &Session<'_>, text: &str, server: &str) -> Result<Projects, Failure> {
    let mut url = session.url(&["projects"]);
    url.query_pairs_mut()
        .append_pair("membership", "true")
        .append_pair("simple", "true")
        .append_pair("order_by", "last_activity_at")
        .append_pair("sort", "desc");
    if !text.is_empty() {
        url.query_pairs_mut()
            .append_pair("search", text)
            .append_pair("search_namespaces", "true");
    }
    let page = session.first_page::<Found>(&url).await?;
    let projects = page.items.into_iter().map(|found| found.project(server));
    Ok(Projects {
        projects: projects.collect(),
        more: page.more,
    })
}

#[derive(Deserialize)]
struct Asked {
    url: String,
}

async fn one(
    user: User,
    State(state): State<AppState>,
    Query(Asked { url }): Query<Asked>,
) -> Result<Json<Project>, Refusal> {
    let server = server_of(&state, &url).await?;
    let name = address::short(&server.address);
    let path = address::project(&url, &server.address).ok_or_else(|| {
        let error = format!("This isn’t the address of a project at {name}.");
        Refusal::new(StatusCode::BAD_REQUEST, error)
    })?;
    let session = connect(user, &state, &server).await?;
    let found = with_open_reviews(&session, &path, &server.address).await;
    found.map(Json).map_err(|failure| match failure {
        Failure::NotFound => Refusal::new(
            StatusCode::NOT_FOUND,
            format!("{name} has no project {path} that your account can see."),
        ),
        _ => refusal(&server, &failure),
    })
}

async fn with_open_reviews(
    session: &Session<'_>,
    path: &str,
    server: &str,
) -> Result<Project, Failure> {
    let found: Found = session.get(&session.url(&["projects", path])).await?;
    let mut opened = session.url(&["projects", &found.id.to_string(), "merge_requests"]);
    opened.query_pairs_mut().append_pair("state", "opened");
    let open_reviews = match session.count(&opened).await {
        Err(Failure::Forbidden | Failure::NotFound) => None,
        counted => counted?,
    };
    Ok(Project {
        open_reviews,
        ..found.project(server)
    })
}

#[derive(Deserialize)]
struct Found {
    id: u64,
    name: String,
    path_with_namespace: String,
    last_activity_at: Option<String>,
}

impl Found {
    fn project(self, server: &str) -> Project {
        let path = self.path_with_namespace;
        let group = path.rsplit_once('/').map_or("", |(group, _)| group);
        Project {
            name: self.name,
            group: group.to_owned(),
            url: format!("{server}{path}"),
            active_at: self.last_activity_at,
            open_reviews: None,
        }
    }
}
