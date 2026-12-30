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
    error::{ApiError, ApiResult},
    model::{Gitlab, Project, time},
    paging::Paging,
    params::Params,
    repository::DEFAULT_BRANCH,
};

const FIRST_NAMESPACE: usize = 501;

pub fn router() -> Router<Shared> {
    Router::new()
        .route("/projects", get(projects))
        .route("/projects/{project}", get(project))
}

impl Project {
    pub fn level(&self, user: Option<u64>) -> u8 {
        self.members
            .iter()
            .find(|(member, _)| Some(*member) == user)
            .map_or(0, |(_, level)| *level)
    }

    pub fn visible_to(&self, user: Option<u64>) -> bool {
        self.public || self.level(user) > 0
    }

    fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }

    fn namespace(&self) -> &str {
        self.path.rsplit_once('/').map_or("", |(path, _)| path)
    }
}

pub fn find_project<'a>(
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

pub fn visible_project<'a>(
    gitlab: &'a Gitlab,
    user: Option<u64>,
    project: &str,
) -> ApiResult<&'a Project> {
    find_project(gitlab, project, |project| project.visible_to(user))
}

async fn projects(
    State(mock): State<Shared>,
    caller: Caller,
    paging: Paging,
    params: Params,
) -> ApiResult<Response> {
    let user = caller.reader()?;
    let membership = params.flag("membership")?.unwrap_or(false);
    let simple = params.flag("simple")?.unwrap_or(false) || user.is_none();
    let words = params.words("search")?;
    let in_groups = params.flag("search_namespaces")?.unwrap_or(false);
    let orders = [
        "created_at",
        "id",
        "name",
        "path",
        "updated_at",
        "last_activity_at",
    ];
    let order = params.choice("order_by", &orders)?;
    let ascending = params.choice("sort", &["desc", "asc"])? == "asc";

    let gitlab = mock.gitlab();
    let matches = |text: &str| {
        let text = text.to_lowercase();
        words.iter().all(|word| text.contains(word))
    };
    let mut found: Vec<&Project> = gitlab
        .projects
        .iter()
        .filter(|it| it.visible_to(user))
        .filter(|it| !membership || it.level(user) > 0)
        .filter(|it| {
            let place = if in_groups { &it.path } else { it.name() };
            matches(place) || matches(it.description)
        })
        .collect();
    found.sort_by_key(|it| it.id);
    match order {
        "id" => {}
        "name" | "path" => found.sort_by_key(|it| it.name()),
        "updated_at" | "last_activity_at" => found.sort_by_key(|it| it.last_activity_at()),
        _ => found.sort_by_key(|it| it.created_at),
    }
    if !ascending {
        found.reverse();
    }
    Ok(paging.answer(&found, |project| {
        if simple {
            simple_json(&gitlab, project, &mock.url.base)
        } else {
            project_json(&gitlab, project, user, &mock.url.base)
        }
    }))
}

async fn project(
    State(mock): State<Shared>,
    caller: Caller,
    Path(project): Path<String>,
) -> ApiResult<Json<Value>> {
    let user = caller.reader()?;
    let gitlab = mock.gitlab();
    let project = visible_project(&gitlab, user, &project)?;
    Ok(Json(project_json(&gitlab, project, user, &mock.url.base)))
}

fn simple_json(gitlab: &Gitlab, project: &Project, url: &str) -> Value {
    let web_url = format!("{url}/{}", project.path);
    let host = url.split("://").last().unwrap_or(url);
    let host = host.split([':', '/']).next().unwrap_or(host);
    json!({
        "id": project.id,
        "description": project.description,
        "name": project.name(),
        "name_with_namespace": project.path.replace('/', " / "),
        "path": project.name(),
        "path_with_namespace": project.path,
        "created_at": time(project.created_at),
        "default_branch": DEFAULT_BRANCH,
        "tag_list": [],
        "topics": [],
        "ssh_url_to_repo": format!("git@{host}:{}.git", project.path),
        "http_url_to_repo": format!("{web_url}.git"),
        "web_url": web_url,
        "readme_url": (!project.repository.is_empty())
            .then(|| format!("{web_url}/-/blob/{DEFAULT_BRANCH}/README.md")),
        "forks_count": 0,
        "avatar_url": null,
        "star_count": 0,
        "last_activity_at": time(project.last_activity_at()),
        "visibility": if project.public { "public" } else { "private" },
        "namespace": namespace_json(gitlab, project.namespace(), url),
    })
}

fn namespace_json(gitlab: &Gitlab, path: &str, url: &str) -> Value {
    let mut projects = gitlab.projects.iter();
    let first = projects.position(|it| it.namespace() == path);
    let name = path.rsplit('/').next();
    json!({
        "id": FIRST_NAMESPACE + first.unwrap_or_default(),
        "name": name,
        "path": name,
        "kind": "group",
        "full_path": path,
        "parent_id": null,
        "avatar_url": null,
        "web_url": format!("{url}/groups/{path}"),
    })
}

fn project_json(gitlab: &Gitlab, project: &Project, user: Option<u64>, url: &str) -> Value {
    let mut body = simple_json(gitlab, project, url);
    let level = project.level(user);
    body["archived"] = false.into();
    body["empty_repo"] = project.repository.is_empty().into();
    body["updated_at"] = body["last_activity_at"].clone();
    body["merge_requests_enabled"] = true.into();
    if let (Value::Object(body), Value::Object(merging)) = (&mut body, json!(project.merging)) {
        body.extend(merging);
    }
    body["permissions"] = json!({
        "project_access": (level > 0).then(|| json!({ "access_level": level })),
        "group_access": null,
    });
    body
}
