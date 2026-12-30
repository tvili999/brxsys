use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use super::{ANNA, World, control, mock};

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

async fn situation(gitlab: &str, iid: u32, situation: Value) {
    let path = format!("projects/107/merge_requests/{iid}");
    control(gitlab, Method::PUT, &path, situation).await;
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
