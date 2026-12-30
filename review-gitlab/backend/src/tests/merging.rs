use std::time::Duration;

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use super::{ANNA, BEN, World, arrived, control, fail, mock};

const CARD: u32 = 1;
const BEHIND: u32 = 2;
const RUNNING: u32 = 3;
const FAILED: u32 = 4;
const CONFLICTING: u32 = 5;
const DRAFT: u32 = 6;
const DISCUSSED: u32 = 7;

fn payment(gitlab: &str, iid: u32) -> String {
    format!("{gitlab}example/platform/payments/-/merge_requests/{iid}")
}

fn invoice(gitlab: &str) -> String {
    format!("{gitlab}example/platform/invoices/-/merge_requests/1")
}

async fn situation(gitlab: &str, iid: u32, situation: Value) {
    let path = format!("projects/107/merge_requests/{iid}");
    control(gitlab, Method::PUT, &path, situation).await;
}

async fn push(gitlab: &str, iid: u32) {
    let path = format!("projects/107/merge_requests/{iid}/push");
    control(gitlab, Method::POST, &path, json!({})).await;
}

async fn merges_sent(gitlab: &str) -> usize {
    let arrived = arrived(gitlab).await;
    let is_merge = |it: &&Value| it["path"].as_str().unwrap().ends_with("/merge");
    arrived.iter().filter(is_merge).count()
}

fn why(merging: &Value) -> Option<&str> {
    merging["blocked"]["why"].as_str()
}

impl World {
    async fn merging(&self, user: &str, url: &str) -> Value {
        let path = format!("/review/v1/merging?url={url}");
        let (status, answer) = self.get(user, &path).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        answer
    }

    async fn merge(&self, user: &str, url: &str, version: &Value) -> (u16, Value) {
        let body = json!({ "version": version, "delete_branch": true, "squash": false });
        let path = format!("/review/v1/merge?url={url}");
        let (status, answer) = self.call(user, Method::PUT, &path, body).await;
        (status.as_u16(), answer)
    }

    async fn rebase(&self, user: &str, url: &str, version: &Value) -> (u16, Value) {
        let path = format!("/review/v1/rebase?url={url}");
        let body = json!({ "version": version });
        let (status, answer) = self.call(user, Method::PUT, &path, body).await;
        (status.as_u16(), answer)
    }

    async fn after_rebase(&self, url: &str) -> Value {
        for _ in 0..50 {
            let merging = self.merging(ANNA, url).await;
            if why(&merging) != Some("rebasing") {
                return merging;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("the rebase doesn't end");
    }
}

#[tokio::test]
async fn says_why_it_cant_be_merged() {
    let gitlab = mock("gitlab").await;
    let world = World::connected(&gitlab).await;
    for (iid, reason) in [
        (CARD, None),
        (BEHIND, Some("behind")),
        (RUNNING, Some("pipeline_running")),
        (FAILED, Some("pipeline_failed")),
        (CONFLICTING, Some("conflicts")),
        (DRAFT, Some("draft")),
        (DISCUSSED, Some("other")),
    ] {
        let merging = world.merging(ANNA, &payment(&gitlab, iid)).await;
        assert_eq!(why(&merging), reason, "!{iid}: {merging}");
        assert_eq!(merging["may_merge"], true);
    }
    let behind = world.merging(ANNA, &payment(&gitlab, BEHIND)).await;
    assert_eq!(behind["behind"], 2);
    let failed = world.merging(ANNA, &payment(&gitlab, FAILED)).await;
    assert_eq!(failed["pipeline"]["state"], "failed");
    let pipeline = failed["pipeline"]["url"].as_str().unwrap();
    assert!(pipeline.starts_with(&gitlab), "{pipeline}");
    let discussed = world.merging(ANNA, &payment(&gitlab, DISCUSSED)).await;
    let said = "All discussions have to be resolved first.";
    assert_eq!(discussed["blocked"]["said"], said);
}

#[tokio::test]
async fn an_unknown_reason_is_a_reason() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let url = payment(&gitlab, CARD);
    for (status, reason, words) in [
        ("checking", "checking", None),
        ("unchecked", "checking", None),
        ("not_approved", "other", Some("approval")),
        ("stars_are_wrong", "other", Some("Look in GitLab")),
    ] {
        let body = json!({ "detailed_merge_status": status });
        situation(&gitlab, CARD, body).await;
        let merging = world.merging(ANNA, &url).await;
        assert_eq!(why(&merging), Some(reason), "{status}");
        let said = merging["blocked"]["said"].as_str();
        assert_eq!(said.is_some(), words.is_some(), "{status}");
        assert!(said.unwrap_or_default().contains(words.unwrap_or_default()));
        let (status, error) = world.merge(ANNA, &url, &merging["version"]).await;
        assert_eq!(status, 409, "{error}");
    }
}

#[tokio::test]
async fn says_what_can_be_chosen() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    for (project, delete, squash) in [
        (
            "platform/payments",
            true,
            json!({ "on": false, "fixed": false }),
        ),
        (
            "platform/invoices",
            false,
            json!({ "on": true, "fixed": false }),
        ),
        ("handbook", true, json!({ "on": true, "fixed": true })),
        (
            "platform/monorepo",
            true,
            json!({ "on": false, "fixed": true }),
        ),
    ] {
        let url = format!("{gitlab}example/{project}/-/merge_requests/1");
        let merging = world.merging(ANNA, &url).await;
        assert_eq!(merging["delete_branch"]["on"], delete, "{project}");
        assert_eq!(merging["squash"], squash, "{project}");
    }
}

#[tokio::test]
async fn merges_as_the_user_and_only_once() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let url = payment(&gitlab, CARD);
    let before = world.merging(ANNA, &url).await;
    assert_eq!(
        (&before["me"], &before["state"]),
        (&json!("Anna Example"), &json!("open"))
    );
    let (status, merged) = world.merge(ANNA, &url, &before["version"]).await;
    assert_eq!(
        (status, &merged["state"]),
        (200, &json!("merged")),
        "{merged}"
    );
    assert_eq!(merged["merged"]["by"], "Anna Example");
    assert_eq!(world.merging(BEN, &url).await["merged"], merged["merged"]);
    assert_eq!(world.review(ANNA, &url).await.1["state"], "merged");

    let (status, again) = world.merge(ANNA, &url, &before["version"]).await;
    assert_eq!((status, &again["merged"]), (200, &merged["merged"]));
    assert_eq!(merges_sent(&gitlab).await, 1);
}

#[tokio::test]
async fn merges_only_with_the_right_to() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    for (user, url) in [(BEN, payment(&gitlab, CARD)), (ANNA, invoice(&gitlab))] {
        let merging = world.merging(user, &url).await;
        assert_eq!(merging["may_merge"], false);
        let (status, error) = world.merge(user, &url, &merging["version"]).await;
        assert_eq!(status, 403);
        assert!(error["connect"].is_null(), "{error}");
        assert!(error["error"].as_str().unwrap().contains("into main"));
        assert_eq!(world.merging(user, &url).await["state"], "open");
    }
}

#[tokio::test]
async fn a_refused_merge_doesnt_blame_the_token() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let url = payment(&gitlab, CARD);
    let version = world.merging(ANNA, &url).await["version"].clone();
    let scope = json!({ "kind": "error", "status": 401, "method": "PUT", "times": 1 });
    fail(&gitlab, scope).await;
    let (status, error) = world.merge(ANNA, &url, &version).await;
    assert_eq!((status, &error["connect"]), (403, &Value::Null), "{error}");
}

#[tokio::test]
async fn merges_nothing_after_a_push() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let url = payment(&gitlab, CARD);
    let seen = world.merging(ANNA, &url).await["version"].clone();
    push(&gitlab, CARD).await;
    situation(&gitlab, CARD, json!({ "pipeline": "success" })).await;
    for version in [&seen, &json!(""), &json!("nonsense")] {
        let (status, error) = world.merge(ANNA, &url, version).await;
        assert_eq!((status, &error["outdated"]), (409, &json!(true)), "{error}");
        let (status, error) = world.rebase(ANNA, &url, version).await;
        assert_eq!((status, &error["outdated"]), (409, &json!(true)), "{error}");
    }
    assert_eq!(merges_sent(&gitlab).await, 0);
    assert_eq!(world.merging(ANNA, &url).await["state"], "open");
}

#[tokio::test]
async fn sends_the_commit_that_was_seen() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let url = payment(&gitlab, CARD);
    let version = world.merging(ANNA, &url).await["version"].clone();
    fail(
        &gitlab,
        json!({ "kind": "error", "status": 409, "method": "PUT", "times": 1 }),
    )
    .await;
    let (status, error) = world.merge(ANNA, &url, &version).await;
    assert_eq!((status, &error["outdated"]), (409, &json!(true)));
    let arrived = arrived(&gitlab).await;
    let mut sent = arrived.iter();
    let sent = sent.find(|it| it["method"] == "PUT").unwrap().to_string();
    let head = version.as_str().unwrap().rsplit('-').next().unwrap();
    assert!(sent.contains(head), "{sent}");
}

#[tokio::test]
async fn isnt_sure_without_a_clear_answer_and_doesnt_send_it_again() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    for (iid, failure, state) in [
        (1, json!({ "kind": "delay", "seconds": 1 }), "merged"),
        (2, json!({ "kind": "no_answer" }), "open"),
        (2, json!({ "kind": "error", "status": 502 }), "open"),
    ] {
        let url = format!("{gitlab}example/platform/invoices/-/merge_requests/{iid}");
        let version = world.merging(BEN, &url).await["version"].clone();
        control(&gitlab, Method::DELETE, "requests", Value::Null).await;
        let mut failing = failure.clone();
        failing["method"] = "PUT".into();
        fail(&gitlab, failing).await;
        let (_, error) = world.merge(BEN, &url, &version).await;
        assert_eq!(error["unsure"], true, "{failure}: {error}");
        assert_eq!(merges_sent(&gitlab).await, 1, "{failure}");
        assert_eq!(world.merging(BEN, &url).await["state"], state, "{failure}");
        control(&gitlab, Method::DELETE, "failures", Value::Null).await;
    }
}

#[tokio::test]
async fn rebases_into_a_new_version() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let url = payment(&gitlab, BEHIND);
    let before = world.merging(ANNA, &url).await["version"].clone();
    let (status, started) = world.rebase(ANNA, &url, &before).await;
    assert_eq!(
        (status, why(&started)),
        (200, Some("rebasing")),
        "{started}"
    );
    let (status, again) = world.rebase(ANNA, &url, &before).await;
    assert_eq!((status, why(&again)), (200, Some("rebasing")), "{again}");
    let after = world.after_rebase(&url).await;
    assert_ne!(after["version"], before);
    assert_eq!(
        (&after["behind"], why(&after)),
        (&json!(0), Some("pipeline_running"))
    );
    situation(&gitlab, BEHIND, json!({ "pipeline": "success" })).await;
    let (status, merged) = world.merge(ANNA, &url, &after["version"]).await;
    assert_eq!((status, &merged["state"]), (200, &json!("merged")));
}

#[tokio::test]
async fn says_why_a_rebase_failed() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let url = payment(&gitlab, CONFLICTING);
    let before = world.merging(ANNA, &url).await["version"].clone();
    world.rebase(ANNA, &url, &before).await;
    let after = world.after_rebase(&url).await;
    assert_eq!(after["version"], before);
    let failed = after["failed"].as_str().unwrap();
    assert!(failed.starts_with("Rebase locally"), "{failed}");

    let of_another = format!("{gitlab}example/handbook/-/merge_requests/1");
    let version = world.merging(BEN, &of_another).await["version"].clone();
    fail(
        &gitlab,
        json!({ "kind": "error", "status": 403, "path": "/rebase" }),
    )
    .await;
    let (status, error) = world.rebase(BEN, &of_another, &version).await;
    assert_eq!(status, 403);
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains("push to the branch")
    );
}
