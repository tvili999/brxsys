use axum::http::{Method, StatusCode};
use brxsys_review_provider_api::{Change, Commit, Commits, Files};
use serde_json::{Value, json};

use super::{ANNA, BEN, SHOP, World, arrived, control, fail, mock};

const EVERY_MESSAGE: &str = "example/platform/web/shop/-/merge_requests/5";
const LARGE: &str = "example/platform/web/shop/-/merge_requests/3";

async fn push(gitlab: &str) {
    let push = json!({ "files": { "docs/new.md": "New\n" } });
    let path = "projects/101/merge_requests/1/push";
    control(gitlab, Method::POST, path, push).await;
}

impl World {
    async fn commits(&self, url: &str, version: &str) -> Commits {
        let path = format!("/review/v1/commits?url={url}&version={version}");
        let (status, answer) = self.get(ANNA, &path).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        serde_json::from_value(answer).unwrap()
    }

    async fn commit(&self, user: &str, url: &str, id: &str) -> (StatusCode, Value) {
        let path = format!("/review/v1/commits/{id}?url={url}");
        self.get(user, &path).await
    }

    async fn commit_files(&self, user: &str, url: &str, id: &str) -> (StatusCode, Value) {
        let path = format!("/review/v1/commits/{id}/files?url={url}");
        self.get(user, &path).await
    }
}

fn first_lines(commits: &Commits) -> Vec<&str> {
    let messages = commits.commits.iter();
    let lines = messages.map(|commit| commit.message.lines().next().unwrap_or_default());
    lines.collect()
}

#[tokio::test]
async fn gives_the_commits_oldest_first_with_their_whole_messages() {
    let gitlab = mock("gitlab").await;
    let world = World::connected(&gitlab).await;
    let found = world.commits(&format!("{gitlab}{SHOP}"), "").await;
    assert_eq!(
        first_lines(&found),
        [
            "Calculate the day of the delivery",
            "Show the delivery date in the basket",
            "Give the number of workdays a name",
            "Write down when orders arrive",
        ]
    );
    let second = &found.commits[1];
    assert!(second.message.ends_with("- Prices have a `€`"));
    assert_eq!(second.author, "Anna Example");
    assert!(second.created_at.contains('T'));
    assert_eq!((second.added, second.removed), (None, None));

    let every = world.commits(&format!("{gitlab}{EVERY_MESSAGE}"), "").await;
    assert_eq!(every.commits.len(), 8);
    assert!(every.commits.iter().any(|commit| commit.message.is_empty()));
}

#[tokio::test]
async fn one_commit_has_its_lines_counted_and_its_files() {
    let gitlab = mock("gitlab").await;
    let world = World::connected(&gitlab).await;
    let url = format!("{gitlab}{SHOP}");
    for listed in world.commits(&url, "").await.commits {
        let (_, answer) = world.commit(ANNA, &url, &listed.id).await;
        let alone: Commit = serde_json::from_value(answer).unwrap();
        let (_, answer) = world.commit_files(ANNA, &url, &listed.id).await;
        let files: Files = serde_json::from_value(answer).unwrap();
        assert_eq!(files.version, listed.id);
        let count = |lines: Vec<Option<u32>>| Some(lines.into_iter().flatten().sum());
        let added = count(files.files.iter().map(|file| file.added).collect());
        let removed = count(files.files.iter().map(|file| file.removed).collect());
        let counted = Commit {
            added,
            removed,
            ..listed
        };
        assert_eq!(alone, counted);
    }
}

#[tokio::test]
async fn a_large_commit_comes_with_all_its_pages() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let url = format!("{gitlab}{LARGE}");
    let commits = world.commits(&url, "").await.commits;
    let mut paths = vec![];
    for commit in &commits {
        let (_, answer) = world.commit_files(ANNA, &url, &commit.id).await;
        let files: Files = serde_json::from_value(answer).unwrap();
        paths.push(files.files.len());
    }
    assert_eq!(paths, [1, 159, 160]);
}

#[tokio::test]
async fn a_merge_commit_is_compared_with_its_first_parent() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let list = format!("{gitlab}api/v4/projects/101/repository/commits?private_token=mock-anna");
    let list = reqwest::get(list).await.unwrap().bytes().await.unwrap();
    let list: Vec<Value> = serde_json::from_slice(&list).unwrap();
    let is_merge = |it: &&Value| it["title"] == "Merge branch 'search' into 'main'";
    let merge = list.iter().find(is_merge).unwrap()["id"].as_str().unwrap();
    let (_, answer) = world
        .commit_files(ANNA, &format!("{gitlab}{SHOP}"), merge)
        .await;
    let files: Files = serde_json::from_value(answer).unwrap();
    let changed: Vec<_> = files
        .files
        .iter()
        .map(|file| (file.new_path.as_str(), file.change))
        .collect();
    assert_eq!(changed, [("src/search.ts", Change::Added)]);
}

#[tokio::test]
async fn an_older_version_has_its_own_commits() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let url = format!("{gitlab}{SHOP}");
    let before = world.commits(&url, "").await;
    push(&gitlab).await;
    assert_eq!(world.commits(&url, &before.version).await, before);
    let newest = world.commits(&url, "gone").await;
    assert_eq!(newest.commits.len(), before.commits.len() + 1);
    assert_ne!(newest.version, before.version);
}

#[tokio::test]
async fn a_push_while_the_commits_are_read_doesnt_mix_versions() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let url = format!("{gitlab}{SHOP}");
    let before = world.commits(&url, "").await;
    let slow = json!({ "kind": "delay", "seconds": 0.2, "path": "/versions", "times": 1 });
    fail(&gitlab, slow).await;
    let pushed = async {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        push(&gitlab).await;
    };
    let (found, ()) = tokio::join!(world.commits(&url, &before.version), pushed);
    assert_eq!(found, before);
}

#[tokio::test]
async fn a_new_merge_request_without_changes_has_no_commits() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let url = format!("{gitlab}example/platform/web/shop/-/merge_requests/2");
    assert!(world.commits(&url, "").await.commits.is_empty());
}

#[tokio::test]
async fn only_whole_hashes_are_asked_for() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let url = format!("{gitlab}{SHOP}");
    let before = arrived(&gitlab).await.len();
    for name in ["main", "..", "%2e%2e%2fbranches", "1234567"] {
        for (status, answer) in [
            world.commit(ANNA, &url, name).await,
            world.commit_files(ANNA, &url, name).await,
        ] {
            assert_eq!(status, StatusCode::NOT_FOUND, "{name}: {answer}");
        }
    }
    assert_eq!(arrived(&gitlab).await.len(), before);
}

#[tokio::test]
async fn a_commit_that_isnt_there_or_cant_be_seen_is_missing() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let id = "0123456789".repeat(4);
    let (status, answer) = world.commit(ANNA, &format!("{gitlab}{SHOP}"), &id).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let error = answer["error"].as_str().unwrap();
    assert!(error.contains("no commit 01234567 that"), "{error}");

    let hidden = format!("{gitlab}example/platform/api/-/merge_requests/1");
    let path = format!("/review/v1/commits?url={hidden}");
    let commits: Commits = serde_json::from_value(world.get(BEN, &path).await.1).unwrap();
    let id = &commits.commits[0].id;
    assert_eq!(world.commit(BEN, &hidden, id).await.0, StatusCode::OK);
    let (status, _) = world.commit_files(ANNA, &hidden, id).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
