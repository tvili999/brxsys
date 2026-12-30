use axum::http::StatusCode;
use brxsys_review_provider_api::{Error, Merging, State, Why};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::{Client, address};

pub fn path(what: &str, number: u32) -> String {
    format!("/review/v1/{what}?url={}", address(number))
}

impl Client {
    async fn put<T: DeserializeOwned>(
        &self,
        what: &str,
        number: u32,
        body: Value,
    ) -> (StatusCode, T) {
        let user = [("x-brxsys-user", "1")];
        let path = path(what, number);
        let sent = self.send_with("PUT", &path, &user, body.to_string());
        let (status, body) = sent.await;
        (status, serde_json::from_slice(&body).unwrap())
    }

    async fn merging(&self, number: u32) -> Merging {
        self.get(&path("merging", number)).await.1
    }
}

fn merge(version: &str) -> Value {
    json!({ "version": version, "delete_branch": true, "squash": false })
}

#[tokio::test]
async fn only_a_person_can_merge_and_rebase() {
    let client = Client::new();
    let for_user = [("x-brxsys-user", "1"), ("x-brxsys-for-user", "1")];
    for what in ["merge", "rebase"] {
        for (headers, expected) in [
            (&for_user[..], StatusCode::FORBIDDEN),
            (&[], StatusCode::UNAUTHORIZED),
        ] {
            let (path, body) = (path(what, 41), merge("1").to_string());
            let (status, _) = client.send_with("PUT", &path, headers, body).await;
            assert_eq!(status, expected, "{what}");
        }
    }
    assert_eq!(client.merging(41).await.state, State::Open);
}

#[tokio::test]
async fn merges_for_the_user_until_it_is_undone() {
    let client = Client::new();
    let (status, merged) = client.put::<Merging>("merge", 41, merge("1")).await;
    assert_eq!((status, merged.state), (StatusCode::OK, State::Merged));
    assert_eq!(client.merging(41).await, merged);
    let (_, again) = client.put::<Merging>("merge", 41, merge("1")).await;
    assert_eq!(again, merged);

    let of_ben = [("x-brxsys-user", "2")];
    let (_, body) = client.send("GET", &path("merging", 41), &of_ben).await;
    let of_ben: Merging = serde_json::from_slice(&body).unwrap();
    assert_eq!(of_ben.state, State::Open);

    let user = [("x-brxsys-user", "1")];
    client.send("DELETE", "/api/changes", &user).await;
    assert_eq!(client.merging(41).await.state, State::Open);
}

#[tokio::test]
async fn merges_only_the_newest_version_and_only_what_can_be() {
    let client = Client::new();
    let (status, error) = client.put::<Error>("merge", 41, merge("0")).await;
    assert_eq!((status, error.outdated), (StatusCode::CONFLICT, true));
    for number in [42, 45, 49] {
        let (status, error) = client.put::<Error>("merge", number, merge("1")).await;
        assert_eq!((status, error.outdated), (StatusCode::CONFLICT, false));
    }
}

#[tokio::test]
async fn can_be_merged_after_a_rebase_which_is_a_new_version() {
    let client = Client::new();
    let before = client.merging(49).await;
    assert_eq!(before.blocked.unwrap().why, Why::Behind);
    let body = json!({ "version": before.version });
    let (_, rebased) = client.put::<Merging>("rebase", 49, body).await;
    assert_eq!((rebased.blocked, rebased.behind), (None, Some(0)));
    assert_ne!(rebased.version, before.version);
    let (status, _) = client
        .put::<Merging>("merge", 49, merge(&rebased.version))
        .await;
    assert_eq!(status, StatusCode::OK);
}
