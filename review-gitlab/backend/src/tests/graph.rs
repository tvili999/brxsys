use std::collections::HashSet;

use axum::http::{Method, StatusCode};
use brxsys_review_provider_api::{Files, History, ProjectCommit, Refs};
use serde_json::{Value, json};

use super::{ANNA, World, arrived, control, fail, mock};

const SHOP: &str = "example/platform/web/shop";
const MONOREPO: &str = "example/platform/monorepo";

impl World {
    async fn graph(&self, what: &str, project: &str, rest: &str) -> (StatusCode, Value) {
        let path = format!("/review/v1/project/{what}?url={project}{rest}");
        self.get(ANNA, &path).await
    }

    async fn refs(&self, project: &str) -> Refs {
        let (status, answer) = self.graph("refs", project, "").await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        serde_json::from_value(answer).unwrap()
    }

    async fn page(&self, project: &str, rest: &str) -> History {
        let (status, answer) = self.graph("commits", project, rest).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        serde_json::from_value(answer).unwrap()
    }

    async fn whole_history(&self, project: &str, rest: &str) -> Vec<ProjectCommit> {
        let mut page = self.page(project, rest).await;
        let mut all = page.commits;
        while let Some(next) = page.next {
            page = self.page(project, &format!("{rest}&page={next}")).await;
            all.extend(page.commits);
        }
        all
    }
}

async fn push(gitlab: &str, project: u64) {
    let path = format!("projects/{project}/merge_requests/1/push");
    control(gitlab, Method::POST, &path, json!({})).await;
}

fn ids(commits: &[ProjectCommit]) -> Vec<&str> {
    commits.iter().map(|it| it.commit.id.as_str()).collect()
}

fn check_that_no_parent_is_above_its_child(commits: &[ProjectCommit]) {
    let mut seen = HashSet::new();
    for it in commits {
        assert!(seen.insert(&it.commit.id), "twice: {}", it.commit.message);
        assert!(it.parents.iter().all(|parent| !seen.contains(parent)));
    }
}

#[tokio::test]
async fn gives_the_branches_and_tags_with_their_commits() {
    let gitlab = mock("gitlab").await;
    let world = World::connected(&gitlab).await;
    let shop = format!("{gitlab}{SHOP}");
    let refs = world.refs(&shop).await;
    assert_eq!(refs.default_branch.as_deref(), Some("main"));
    let names: Vec<&str> = refs.branches.iter().map(|it| it.name.as_str()).collect();
    assert!(names.contains(&"feature-5-examples") && names.contains(&"main"));
    let tags: Vec<&str> = refs.tags.iter().map(|it| it.name.as_str()).collect();
    assert_eq!(tags, ["v1.0.0", "v0.1.0"]);

    let commits = world.whole_history(&shop, "").await;
    let known = ids(&commits);
    for named in refs.branches.iter().chain(&refs.tags) {
        assert!(known.contains(&named.commit.as_str()), "{}", named.name);
    }
}

#[tokio::test]
async fn gives_every_branch_of_a_large_project() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let refs = world.refs(&format!("{gitlab}{MONOREPO}")).await;
    assert!(refs.branches.len() > 100);
}

#[tokio::test]
async fn gives_all_commits_with_no_parent_above_its_child() {
    let gitlab = mock("gitlab").await;
    let world = World::connected(&gitlab).await;
    let shop = format!("{gitlab}{SHOP}");
    let commits = world.whole_history(&shop, "").await;
    check_that_no_parent_is_above_its_child(&commits);
    let merge = commits.iter().find(|it| {
        let message = &it.commit.message;
        message == "Merge branch 'search' into 'main'"
    });
    let merge = merge.unwrap();
    assert_eq!(merge.parents.len(), 2);
    assert_eq!(merge.url, format!("{shop}/-/commit/{}", merge.commit.id));
    assert!(commits.last().unwrap().parents.is_empty());

    let monorepo = world
        .whole_history(&format!("{gitlab}{MONOREPO}"), "")
        .await;
    assert!(monorepo.len() > 1000);
    check_that_no_parent_is_above_its_child(&monorepo);
}

#[tokio::test]
async fn gives_the_commits_of_one_branch() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let monorepo = format!("{gitlab}{MONOREPO}");
    let refs = world.refs(&monorepo).await;
    let main = refs.branches.iter().find(|it| it.name == "main").unwrap();
    let from = format!("&from={}", main.commit);
    let before = world.page(&monorepo, &from).await;
    push(&gitlab, 104).await;
    let next = format!("{from}&page={}", before.next.unwrap());
    let after = world.page(&monorepo, &next).await;
    let both = [before.commits, after.commits].concat();
    assert_eq!((both.len(), &both[0].commit.id), (200, &main.commit));
    check_that_no_parent_is_above_its_child(&both);
}

#[tokio::test]
async fn a_page_that_shifted_is_refused() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let monorepo = format!("{gitlab}{MONOREPO}");
    let next = world.page(&monorepo, "").await.next.unwrap();
    let rest = format!("&page={next}");
    world.page(&monorepo, &rest).await;
    push(&gitlab, 104).await;
    let (status, answer) = world.graph("commits", &monorepo, &rest).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(answer["outdated"], true);
}

#[tokio::test]
async fn a_push_while_a_page_is_read_is_noticed() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let monorepo = format!("{gitlab}{MONOREPO}");
    let rest = format!("&page={}", world.page(&monorepo, "").await.next.unwrap());
    let slow = json!({ "kind": "delay", "seconds": 0.2, "path": "/commits", "times": 1 });
    fail(&gitlab, slow).await;
    let pushed = async {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        push(&gitlab, 104).await;
    };
    let ((status, _), ()) = tokio::join!(world.graph("commits", &monorepo, &rest), pushed);
    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn one_commit_has_its_message_and_files() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let shop = format!("{gitlab}{SHOP}");
    let listed = world.page(&shop, "").await.commits;
    let merge = listed.iter().find(|it| it.parents.len() == 2).unwrap();
    let id = &merge.commit.id;
    let (_, answer) = world.graph(&format!("commits/{id}"), &shop, "").await;
    let alone: ProjectCommit = serde_json::from_value(answer).unwrap();
    assert_eq!(
        (&alone.parents, &alone.url, &alone.commit.message),
        (&merge.parents, &merge.url, &merge.commit.message)
    );
    let (_, answer) = world.graph(&format!("commits/{id}/files"), &shop, "").await;
    let files: Files = serde_json::from_value(answer).unwrap();
    assert_eq!(&files.version, id);
    let count: u32 = files.files.iter().filter_map(|file| file.added).sum();
    assert_eq!(alone.commit.added, Some(count));

    let gone = "0123456789".repeat(4);
    let before = arrived(&gitlab).await.len();
    for (name, asked) in [("main", 0), (gone.as_str(), 2)] {
        for what in [format!("commits/{name}"), format!("commits/{name}/files")] {
            let (status, answer) = world.graph(&what, &shop, "").await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{answer}");
        }
        assert_eq!(arrived(&gitlab).await.len(), before + asked);
    }
}

#[tokio::test]
async fn an_empty_repository_has_nothing() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let empty = format!("{gitlab}example/platform/empty");
    let refs = world.refs(&empty).await;
    assert_eq!(refs.default_branch, None);
    assert!(refs.branches.is_empty() && refs.tags.is_empty());
}

#[tokio::test]
async fn says_why_there_is_no_graph() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let shop = format!("{gitlab}{SHOP}");
    for wrong in ["&page=1", "&page=x", "&page=2-main", "&from=main", "&from="] {
        let (status, _) = world.graph("commits", &shop, wrong).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{wrong}");
    }
    let hidden = format!("{gitlab}example/platform/api");
    for what in ["refs", "commits"] {
        let (status, answer) = world.graph(what, &hidden, "").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let error = answer["error"].as_str().unwrap();
        assert!(error.contains("no project example/platform/api"), "{error}");
        let path = format!("/review/v1/project/{what}?url={shop}");
        let for_user = [("x-brxsys-user", ANNA), ("x-brxsys-for-user", ANNA)];
        let (status, _) = world.send(Method::GET, &path, &for_user, Value::Null).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (status, answer) = world.get("3", &path).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(answer["connect"], "/connect?server=1");
    }
    fail(&gitlab, json!({ "kind": "error", "status": 503 })).await;
    let (status, _) = world.graph("refs", &shop, "").await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
}
