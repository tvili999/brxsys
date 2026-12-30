use axum::http::StatusCode;
use brxsys_review_provider_api::{Error, Project, Projects};

use super::Client;

const HOST: &str = "https://git.example.com/";

fn one(path: &str) -> String {
    format!("/review/v1/project?url={HOST}{path}")
}

#[tokio::test]
async fn lists_and_finds_its_projects() {
    let client = Client::new();
    let list = format!("/review/v1/projects?host={HOST}");
    let (status, all) = client.get::<Projects>(&list).await;
    assert_eq!((status, all.projects.len()), (StatusCode::OK, 4));
    let (_, some) = client
        .get::<Projects>(&format!("{list}&search=FRIEND"))
        .await;
    assert_eq!(some.projects, all.projects[1..2]);
    let (_, board) = client.get::<Project>(&one("example/board/")).await;
    assert_eq!(board.url, all.projects[0].url);
    assert!(board.open_reviews > Some(1));
    let (_, renamed) = client.get::<Project>(&one("example/old-tools")).await;
    assert_eq!(renamed.url, format!("{HOST}example/tools"));
}

#[tokio::test]
async fn refuses_what_it_doesnt_have() {
    let client = Client::new();
    let (status, _) = client.get::<Error>(&one("example/gone")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    for path in ["project?url=nonsense", "projects?host=https://example.org/"] {
        let (status, _) = client.get::<Error>(&format!("/review/v1/{path}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}");
    }
    let for_user = [("x-brxsys-user", "1"), ("x-brxsys-for-user", "1")];
    let (status, _) = client.send("GET", &one("example/board"), &for_user).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}
