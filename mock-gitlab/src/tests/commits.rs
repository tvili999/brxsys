use std::collections::HashSet;

use serde_json::{Value, json};

use super::Client;

const SHOP: &str = "/api/v4/projects/101/repository";
const MONOREPO: &str = "/api/v4/projects/104/repository";

async fn all_pages(client: &Client, path: &str) -> Vec<Value> {
    let mut found = Vec::new();
    let mut next = "1".to_owned();
    while !next.is_empty() {
        let page = format!("{path}&per_page=100&page={next}");
        let page = client.get(&page, "mock-anna").await;
        assert_eq!(page.status, 200);
        found.extend(page.json.as_array().unwrap().clone());
        next = page.header("x-next-page").to_owned();
    }
    found
}

fn ids(commits: &[Value]) -> Vec<&str> {
    commits
        .iter()
        .map(|it| it["id"].as_str().unwrap())
        .collect()
}

fn a_parent_comes_before_its_child(commits: &[Value]) -> bool {
    let mut seen = HashSet::new();
    commits.iter().any(|commit| {
        seen.insert(commit["id"].as_str().unwrap());
        let mut parents = commit["parent_ids"].as_array().unwrap().iter();
        parents.any(|parent| seen.contains(parent.as_str().unwrap()))
    })
}

#[tokio::test]
async fn topo_has_no_parent_before_its_child() {
    let client = Client::new();
    for repository in [SHOP, MONOREPO] {
        for which in ["all=true", "ref_name=main"] {
            let list = format!("{repository}/commits?{which}");
            let topo = all_pages(&client, &format!("{list}&order=topo")).await;
            assert!(!a_parent_comes_before_its_child(&topo), "{list}");
            let by_date = all_pages(&client, &list).await;
            let same: HashSet<&str> = ids(&by_date).into_iter().collect();
            assert_eq!(ids(&topo).into_iter().collect::<HashSet<_>>(), same);
            assert_eq!((topo.len(), by_date.len()), (same.len(), same.len()));
        }
    }
    let by_date = all_pages(&client, &format!("{SHOP}/commits?all=true")).await;
    assert!(a_parent_comes_before_its_child(&by_date));
}

#[tokio::test]
async fn the_history_of_a_branch_or_tag_ends_at_the_root() {
    let client = Client::new();
    let main = all_pages(&client, &format!("{SHOP}/commits?order=topo")).await;
    assert_eq!(main[0]["title"], "Say how to run the tests");
    assert_eq!(main[1]["parent_ids"].as_array().unwrap().len(), 2);
    assert_eq!(main.last().unwrap()["title"], "Initial commit");
    assert_eq!(main.last().unwrap()["parent_ids"], json!([]));

    let tag = all_pages(&client, &format!("{SHOP}/commits?ref_name=v1.0.0")).await;
    assert_eq!(tag[0]["title"], "Add a banner for the sale");
    assert_ne!(tag[0]["author_name"], tag[0]["committer_name"]);
    let branch = "ref_name=feature-5-examples&order=topo";
    let branch = all_pages(&client, &format!("{SHOP}/commits?{branch}")).await;
    let below = all_pages(&client, &format!("{SHOP}/commits?ref_name=feature-5")).await;
    assert_eq!(branch[1]["id"], below[0]["id"]);
    let unknown = all_pages(&client, &format!("{SHOP}/commits?ref_name=nothing")).await;
    assert_eq!(unknown, Vec::<Value>::new());
}

#[tokio::test]
async fn all_has_trial_merges_that_are_on_no_branch_and_no_tag() {
    let client = Client::new();
    let all = all_pages(&client, &format!("{SHOP}/commits?all=true")).await;
    let mut referenced: HashSet<String> = HashSet::new();
    for kind in ["branches", "tags"] {
        for named in all_pages(&client, &format!("{SHOP}/{kind}?")).await {
            let name = named["name"].as_str().unwrap();
            let log = all_pages(&client, &format!("{SHOP}/commits?ref_name={name}")).await;
            referenced.extend(ids(&log).into_iter().map(str::to_owned));
        }
    }
    let trials: Vec<&Value> = all
        .iter()
        .filter(|commit| !referenced.contains(commit["id"].as_str().unwrap()))
        .collect();
    let titles: Vec<&str> = trials
        .iter()
        .map(|it| it["title"].as_str().unwrap())
        .collect();
    assert_eq!(
        titles,
        [
            "Merge branch 'feature-5' into 'main'",
            "Merge branch 'feature-3' into 'main'",
            "Merge branch 'feature-1' into 'main'",
        ]
    );
    let basket = client
        .get("/api/v4/projects/101/merge_requests/1", "mock-anna")
        .await;
    assert_eq!(trials[2]["parent_ids"][1], basket.json["sha"]);
}

#[tokio::test]
async fn lists_of_commits_have_no_total() {
    let client = Client::new();
    let page = client
        .get(&format!("{SHOP}/commits?per_page=2"), "mock-anna")
        .await;
    assert_eq!(page.json.as_array().unwrap().len(), 2);
    assert_eq!(page.header("x-next-page"), "2");
    assert!(!page.headers.contains_key("x-total"));
    assert!(!page.headers.contains_key("x-total-pages"));
    assert!(page.header("link").contains("rel=\"next\""));
    assert!(!page.header("link").contains("rel=\"last\""));
}

#[tokio::test]
async fn one_commit_has_stats_and_a_diff() {
    let client = Client::new();
    let head = format!("{SHOP}/commits/feature-1");
    let commit = client.get(&head, "mock-anna").await.json;
    assert_eq!(commit["title"], "Write down when orders arrive");
    assert_eq!(
        commit["stats"],
        json!({ "additions": 3, "deletions": 0, "total": 3 })
    );
    assert_eq!(commit["parent_ids"].as_array().unwrap().len(), 1);
    let id = commit["id"].as_str().unwrap();
    for name in [id, &id[..8]] {
        let same = client
            .get(&format!("{SHOP}/commits/{name}"), "mock-anna")
            .await;
        assert_eq!(same.json, commit);
    }

    let diff = client
        .get(&format!("{head}/diff?unidiff=true"), "mock-anna")
        .await;
    assert_eq!(diff.header("x-total"), "1");
    let text = diff.json[0]["diff"].as_str().unwrap();
    assert!(text.starts_with("--- /dev/null\n+++ b/docs/Delivery"));
    assert_eq!(diff.json[0]["generated_file"], Value::Null);

    for path in ["commits/nothing", "commits/nothing/diff"] {
        let missing = client.get(&format!("{SHOP}/{path}"), "mock-anna").await;
        assert_eq!(missing.status, 404);
        assert_eq!(missing.json, json!({ "message": "404 Commit Not Found" }));
    }
}

#[tokio::test]
async fn a_merge_commit_is_compared_with_its_first_parent() {
    let client = Client::new();
    let merged = client
        .get("/api/v4/projects/101/merge_requests/4", "mock-anna")
        .await;
    let id = merged.json["merge_commit_sha"].as_str().unwrap();
    let commit = client
        .get(&format!("{SHOP}/commits/{id}"), "mock-anna")
        .await
        .json;
    assert_eq!(commit["parent_ids"][1], merged.json["sha"]);
    let diff = client
        .get(&format!("{SHOP}/commits/{id}/diff"), "mock-anna")
        .await
        .json;
    assert_eq!(diff.as_array().unwrap().len(), 1);
    assert_eq!(diff[0]["new_path"], "src/Banner.tsx");
    assert_eq!(diff[0]["deleted_file"], true);
}

#[tokio::test]
async fn a_large_commit_has_its_diff_in_pages() {
    let client = Client::new();
    let diff = client
        .get(
            &format!("{SHOP}/commits/feature-3/diff?page=2"),
            "mock-anna",
        )
        .await;
    assert_eq!(
        (diff.header("x-total"), diff.header("x-prev-page")),
        ("160", "1")
    );
    assert_eq!(diff.json.as_array().unwrap().len(), 20);
}

#[tokio::test]
async fn a_push_shows_up_everywhere() {
    let client = Client::new();
    let merge_request = "/api/v4/projects/101/merge_requests/1";
    let before = client.get(merge_request, "mock-anna").await.json["sha"].take();
    let push = "/mock/projects/101/merge_requests/1/push";
    let files = json!({ "files": { "new.md": "New\n" } });
    assert_eq!(client.call("POST", push, "", files).await.status, 201);

    let head = client.get(merge_request, "mock-anna").await.json["sha"].take();
    assert_ne!(head, before);
    let commit = format!("{SHOP}/commits/{}", head.as_str().unwrap());
    assert_eq!(
        client.get(&commit, "mock-anna").await.json["parent_ids"],
        json!([before])
    );
    let diff = client
        .get(&format!("{commit}/diff"), "mock-anna")
        .await
        .json;
    assert_eq!(diff.as_array().unwrap().len(), 1);
    assert_eq!(diff[0]["new_path"], "new.md");
    let commits = client
        .get(&format!("{merge_request}/commits"), "mock-anna")
        .await
        .json;
    assert_eq!((&commits[0]["id"], &commits[1]["id"]), (&head, &before));
    let branches = all_pages(&client, &format!("{SHOP}/branches?")).await;
    let branch = branches
        .iter()
        .find(|it| it["name"] == "feature-1")
        .unwrap();
    assert_eq!(branch["commit"]["id"], head);
    let log = all_pages(&client, &format!("{SHOP}/commits?ref_name=feature-1")).await;
    assert_eq!(log[0]["id"], head);
    let all = all_pages(&client, &format!("{SHOP}/commits?all=true")).await;
    assert!(all.iter().any(|it| it["id"] == head));
    assert!(all.iter().any(|it| it["parent_ids"][1] == head));
    let newest = "/api/v4/projects?order_by=last_activity_at&simple=true";
    let projects = client.get(newest, "mock-anna").await.json;
    assert_eq!(projects[0]["id"], 101);
    let newest = "/api/v4/projects/101/merge_requests?order_by=updated_at";
    let merge_requests = client.get(newest, "mock-anna").await.json;
    assert_eq!(merge_requests[0]["sha"], head);
}

#[tokio::test]
async fn messages_are_whole_and_of_every_kind() {
    let client = Client::new();
    let path = "/api/v4/projects/101/merge_requests/5/commits";
    let commits = client.get(path, "mock-anna").await.json;
    let commits: Vec<&Value> = commits.as_array().unwrap().iter().rev().collect();
    let message = |at: usize| commits[at]["message"].as_str().unwrap();
    assert_eq!(commits[0]["title"], message(0));
    assert!(message(1).contains("\n## What's in it\n\n- The **lines**"));
    assert!(message(3).contains("\nCo-authored-by: Ben Example <ben@example.com>\n"));
    assert!(message(4).contains("<script>"));
    assert_eq!(
        (&commits[5]["title"], message(5)),
        (&json!("No commit message"), "")
    );
    assert_eq!(commits[6]["title"], "");
    assert!(message(7).len() > 20_000);
    let authors: HashSet<&str> = commits
        .iter()
        .map(|it| it["author_name"].as_str().unwrap())
        .collect();
    assert_eq!(authors.len(), 3);
}

#[tokio::test]
async fn one_project_has_a_long_history_with_many_branches() {
    let client = Client::new();
    let main = all_pages(&client, &format!("{MONOREPO}/commits?")).await;
    assert!(main.len() > 1000);
    let branches = client
        .get(&format!("{MONOREPO}/branches"), "mock-anna")
        .await;
    assert!(branches.header("x-total").parse::<usize>().unwrap() > 100);
}
