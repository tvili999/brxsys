use axum::http::{Method, StatusCode};
use brxsys_review_provider_api::{Project, Projects};
use serde_json::{Value, json};

use super::{ANNA, BEN, World, arrived, control, fail, mock};

const CARA: &str = "3";

async fn list(world: &World, user: &str, host: &str, search: &str) -> Projects {
    let path = format!("/review/v1/projects?host={host}&search={search}");
    let (status, answer) = world.get(user, &path).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    serde_json::from_value(answer).unwrap()
}

async fn one(world: &World, user: &str, url: &str) -> (StatusCode, Value) {
    world
        .get(user, &format!("/review/v1/project?url={url}"))
        .await
}

async fn found(world: &World, user: &str, url: &str) -> Project {
    let (status, answer) = one(world, user, url).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    serde_json::from_value(answer).unwrap()
}

fn names(projects: &Projects) -> Vec<&str> {
    projects
        .projects
        .iter()
        .map(|it| it.name.as_str())
        .collect()
}

#[tokio::test]
async fn lists_the_users_own_projects() {
    let gitlab = mock("gitlab").await;
    let world = World::connected(&gitlab).await;
    world.connect(CARA, &gitlab, "mock-cara").await;
    let own = list(&world, CARA, &gitlab, "").await;
    assert_eq!((names(&own), own.more), (vec!["notes"], false));
    assert_eq!(own.projects[0].group, "example");
    assert_eq!(own.projects[0].url, format!("{gitlab}example/notes"));
    assert!(own.projects[0].active_at.is_some());

    let by_name = list(&world, ANNA, &gitlab, "SHO").await;
    assert_eq!(names(&by_name), ["shop"]);
    let by_group = list(&world, ANNA, &gitlab, "libraries").await;
    assert_eq!(by_group.projects.len(), 24);
    let special = list(&world, ANNA, &gitlab, "%26membership%3Dfalse").await;
    assert_eq!(names(&special), Vec::<&str>::new());
}

#[tokio::test]
async fn a_thousand_projects_take_one_request() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    control(&gitlab, Method::POST, "projects", json!({ "count": 1000 })).await;
    let before = arrived(&gitlab).await.len();
    let first = list(&world, ANNA, &gitlab, "").await;
    assert_eq!((first.projects.len(), first.more), (100, true));
    assert_eq!(arrived(&gitlab).await.len(), before + 1);
    let last = list(&world, ANNA, &gitlab, "project-1000").await;
    assert_eq!((names(&last), last.more), (vec!["project-1000"], false));
}

#[tokio::test]
async fn a_project_has_its_number_of_open_merge_requests() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let shop = format!("{gitlab}example/platform/web/shop");
    for asked in [shop.clone(), format!("{shop}/-/merge_requests/1")] {
        let project = found(&world, ANNA, &asked).await;
        assert_eq!((&project.url, project.open_reviews), (&shop, Some(4)));
        assert_eq!(project.group, "example/platform/web");
    }
    let empty = format!("{gitlab}example/platform/empty");
    assert_eq!(found(&world, ANNA, &empty).await.open_reviews, Some(0));

    let switched_off = json!({ "kind": "error", "status": 403, "path": "/merge_requests" });
    fail(&gitlab, switched_off).await;
    assert_eq!(found(&world, ANNA, &shop).await.open_reviews, None);
}

#[tokio::test]
async fn a_renamed_project_is_found_by_its_former_address() {
    let gitlab = mock("gitlab").await;
    let world = World::connected(&gitlab).await;
    let shop = format!("{gitlab}example/platform/web/shop");
    let renaming = json!({ "path": "example/store" });
    control(&gitlab, Method::PUT, "projects/101", renaming).await;
    let project = found(&world, ANNA, &shop).await;
    assert_eq!(project.url, format!("{gitlab}example/store"));
    assert_eq!(
        (project.name.as_str(), project.open_reviews),
        ("store", Some(4))
    );
}

#[tokio::test]
async fn says_why_there_are_none() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let api = format!("{gitlab}example/platform/api");
    assert_eq!(one(&world, BEN, &api).await.0, StatusCode::OK);
    let (hidden, answer) = one(&world, ANNA, &api).await;
    assert_eq!(hidden, StatusCode::NOT_FOUND);
    let error = answer["error"].as_str().unwrap();
    assert!(error.contains("no project example/platform/api"), "{error}");
    for wrong in [gitlab.clone(), "https://git.example.org/a/b".into()] {
        let (status, _) = one(&world, ANNA, &wrong).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{wrong}");
    }

    let projects = format!("/review/v1/projects?host={gitlab}");
    let (status, answer) = world.get(CARA, &projects).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(answer["connect"], "/connect?server=1");
    let elsewhere = "/review/v1/projects?host=https://git.example.org/";
    assert_eq!(world.get(ANNA, elsewhere).await.0, StatusCode::BAD_REQUEST);

    fail(&gitlab, json!({ "kind": "error", "status": 401 })).await;
    for path in [&projects, &format!("/review/v1/project?url={api}")] {
        let (status, answer) = world.get(ANNA, path).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(answer["connect"], "/connect?server=1&why=unknown");
    }
    control(&gitlab, Method::DELETE, "failures", Value::Null).await;
    fail(&gitlab, json!({ "kind": "error", "status": 503 })).await;
    assert_eq!(world.get(ANNA, &projects).await.0, StatusCode::BAD_GATEWAY);
}
