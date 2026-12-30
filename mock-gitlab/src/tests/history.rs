use std::collections::BTreeMap;

use super::Client;
use crate::{diff::File, repository::Repository};

type Texts = BTreeMap<String, String>;

fn apply(texts: &mut Texts, changes: &[File], context: &str) {
    for file in changes {
        let old = texts.remove(&file.old_path);
        assert_eq!(old, file.old, "{} in {context}", file.old_path);
    }
    for file in changes {
        if let Some(new) = &file.new {
            texts.insert(file.new_path.clone(), new.clone());
        }
    }
}

fn texts_of_commits(repository: &Repository) -> BTreeMap<&str, Texts> {
    let mut texts_by_commit: BTreeMap<&str, Texts> = BTreeMap::new();
    for commit in repository.commits() {
        let parent = commit.parents.first();
        let mut texts = parent.map_or(Texts::new(), |id| texts_by_commit[id.as_str()].clone());
        apply(&mut texts, &commit.changes_to_first_parent, &commit.message);
        texts_by_commit.insert(&commit.id, texts);
    }
    texts_by_commit
}

pub fn check_that_every_commit_changes_what_its_first_parent_has(client: &Client) {
    let gitlab = client.mock.gitlab();
    for project in &gitlab.projects {
        let texts = texts_of_commits(&project.repository);
        assert_eq!(texts.len(), project.repository.commits().len());
    }
}

#[test]
fn every_commit_changes_what_its_first_parent_has() {
    check_that_every_commit_changes_what_its_first_parent_has(&Client::new());
}

#[tokio::test]
async fn the_commits_of_a_version_together_are_its_changes() {
    let client = Client::new();
    for iid in [1, 2, 4] {
        let push = format!("/mock/projects/101/merge_requests/{iid}/push");
        let pushed = client.call("POST", &push, "", serde_json::json!({})).await;
        assert_eq!(pushed.status, 201);
    }
    let gitlab = client.mock.gitlab();
    for project in &gitlab.projects {
        let texts = texts_of_commits(&project.repository);
        let merge_requests = gitlab.merge_requests.iter();
        for merge_request in merge_requests.filter(|it| it.project == project.id) {
            let head = &merge_request.latest().refs.head;
            let branch = &project.repository.branches[&merge_request.source_branch];
            assert_eq!(branch, head);
            for version in &merge_request.versions {
                let mut expected = texts[version.refs.base.as_str()].clone();
                apply(&mut expected, &version.files, &merge_request.title);
                assert_eq!(texts[version.refs.head.as_str()], expected);
            }
        }
    }
}

#[tokio::test]
async fn the_commits_of_a_merge_request_are_newest_first_without_stats() {
    let client = Client::new();
    let path = "/api/v4/projects/101/merge_requests/1";
    let merge_request = client.get(path, "mock-anna").await.json;
    let commits = client.get(&format!("{path}/commits"), "mock-anna").await;
    assert_eq!(commits.header("x-total"), "4");
    let commits = commits.json.as_array().unwrap().clone();
    let titles: Vec<&str> = commits
        .iter()
        .map(|it| it["title"].as_str().unwrap())
        .collect();
    assert_eq!(
        titles,
        [
            "Write down when orders arrive",
            "Give the number of workdays a name",
            "Show the delivery date in the basket",
            "Calculate the day of the delivery",
        ]
    );
    assert_eq!(commits[0]["id"], merge_request["sha"]);
    assert_eq!(commits[0].get("stats"), None);
    assert_eq!(commits[0]["parent_ids"], serde_json::json!([]));
    assert_eq!(
        commits[2]["message"],
        "Show the delivery date in the basket\n\n- The old date is gone\n- Prices have a `€`"
    );
    let first = client
        .get(&format!("{path}/versions/101"), "mock-anna")
        .await;
    let of_first = first.json["commits"].as_array().unwrap().clone();
    assert_eq!(of_first, commits[2..]);

    let none = client
        .get("/api/v4/projects/101/merge_requests/2/commits", "mock-anna")
        .await;
    assert_eq!(none.json, serde_json::json!([]));
    let hidden = client.get(&format!("{path}/commits"), "mock-cara").await;
    assert_eq!(hidden.status, 404);
}
