use std::collections::HashSet;

use axum::http::StatusCode;
use brxsys_review_provider_api::{Error, Files, History, ProjectCommit, Refs};

use super::Client;

const BOARD: &str = "example/board";

fn graph(what: &str, project: &str, rest: &str) -> String {
    format!("/review/v1/project/{what}?url=https://git.example.com/{project}{rest}")
}

async fn whole_history(client: &Client, rest: &str) -> Vec<ProjectCommit> {
    let mut all = vec![];
    let mut next = String::new();
    loop {
        let path = graph("commits", BOARD, &format!("{rest}{next}"));
        let (status, page) = client.get::<History>(&path).await;
        assert_eq!(status, StatusCode::OK);
        all.extend(page.commits);
        match page.next {
            Some(page) => next = format!("&page={page}"),
            None => return all,
        }
    }
}

#[tokio::test]
async fn every_commit_comes_once_and_before_its_parents() {
    let client = Client::new();
    let commits = whole_history(&client, "").await;
    let mut seen = HashSet::new();
    for it in &commits {
        assert!(seen.insert(&it.commit.id));
        assert!(it.parents.iter().all(|parent| !seen.contains(parent)));
    }
    let mut parents = commits.iter().flat_map(|it| &it.parents);
    assert!(parents.all(|parent| seen.contains(parent)));
    let (_, refs) = client.get::<Refs>(&graph("refs", BOARD, "")).await;
    let mut named = refs.branches.iter().chain(&refs.tags);
    assert!(named.all(|it| seen.contains(&it.commit)));
}

#[tokio::test]
async fn a_branch_has_only_what_its_built_on() {
    let client = Client::new();
    let (_, refs) = client.get::<Refs>(&graph("refs", BOARD, "")).await;
    let website = refs.branches.iter().find(|it| it.name == "website");
    let from = format!("&from={}", website.unwrap().commit);
    let commits = whole_history(&client, &from).await;
    assert_eq!(commits.len(), 2);
    assert!(commits[1].parents.is_empty());
}

#[tokio::test]
async fn a_commit_has_its_files() {
    let client = Client::new();
    let commits = whole_history(&client, "").await;
    let id = &commits[3].commit.id;
    let one = graph(&format!("commits/{id}"), BOARD, "");
    assert_eq!(client.get::<ProjectCommit>(&one).await.1, commits[3]);
    let files = graph(&format!("commits/{id}/files"), BOARD, "");
    let (_, files) = client.get::<Files>(&files).await;
    assert_eq!(files.files[0].added, commits[3].commit.added);
    let gone = graph("commits/gone", BOARD, "");
    assert_eq!(client.get::<Error>(&gone).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_other_projects_are_empty() {
    let client = Client::new();
    let (_, refs) = client.get::<Refs>(&graph("refs", "friends", "")).await;
    assert_eq!((refs.default_branch, refs.branches), (None, vec![]));
    let gone = graph("refs", "example/gone", "");
    assert_eq!(client.get::<Error>(&gone).await.0, StatusCode::NOT_FOUND);
    let wrong = graph("commits", BOARD, "&page=0");
    assert_eq!(client.get::<Error>(&wrong).await.0, StatusCode::BAD_REQUEST);
}
