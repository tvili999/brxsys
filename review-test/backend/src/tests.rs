use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use brxsys_review_provider_api::{Commit, Commits, Error, Files, NoDiff, Provider, Review};
use serde::de::DeserializeOwned;
use tower::ServiceExt;

use crate::samples;

mod graph;
mod merging;
mod projects;
mod reviews;

struct Client(axum::Router);

impl Client {
    fn new() -> Self {
        Self(crate::app())
    }

    async fn send(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
    ) -> (StatusCode, Vec<u8>) {
        self.send_with(method, path, headers, String::new()).await
    }

    async fn send_with(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: String,
    ) -> (StatusCode, Vec<u8>) {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("content-type", "application/json");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = request.body(Body::from(body)).unwrap();
        let response = self.0.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, body.to_vec())
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> (StatusCode, T) {
        let (status, body) = self.send("GET", path, &[("x-brxsys-user", "1")]).await;
        (status, serde_json::from_slice(&body).unwrap())
    }
}

fn review(number: u32) -> String {
    format!("/review/v1/review?url={}", address(number))
}

fn files(number: u32) -> String {
    format!("/review/v1/files?url={}&version=1", address(number))
}

fn commits(number: u32) -> String {
    format!("/review/v1/commits?url={}&version=1", address(number))
}

fn commit(number: u32, id: &str) -> String {
    format!("/review/v1/commits/{id}?url={}", address(number))
}

fn commit_files(number: u32, id: &str) -> String {
    format!("/review/v1/commits/{id}/files?url={}", address(number))
}

fn address(number: u32) -> String {
    format!("https://git.example.com/example/board/-/merge_requests/{number}")
}

#[tokio::test]
async fn answers_only_people() {
    let client = Client::new();
    let for_user = [("x-brxsys-user", "1"), ("x-brxsys-for-user", "1")];
    for path in [
        "/review/v1/provider",
        &review(41),
        &files(41),
        &commits(41),
        &commit(41, "1"),
        &commit_files(41, "1"),
        "/api/account",
        &merging::path("merging", 41),
    ] {
        let (status, _) = client.send("GET", path, &for_user).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
        let (status, _) = client.send("GET", path, &[]).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
    }
}

#[tokio::test]
async fn gives_the_samples_at_the_addresses_it_says() {
    let client = Client::new();
    let (_, provider) = client.get::<Provider>("/review/v1/provider").await;
    for sample in samples::all() {
        assert!(sample.address().starts_with(&provider.addresses[0]));
    }
    let (status, found) = client.get::<Review>(&review(41)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!((found.number.as_str(), found.url), ("!41", address(41)));
    let (_, found) = client.get::<Files>(&files(41)).await;
    assert_eq!(found.files.len(), 6);
}

#[test]
fn an_address_can_go_on_after_the_merge_request() {
    for rest in ["", "/", "/diffs?view=inline", "?x=1", "#note_7"] {
        assert_eq!(samples::number_in(&(address(41) + rest)), Some(41));
    }
    for wrong in ["https://git.example.com/", &address(41)[1..], "41"] {
        assert_eq!(samples::number_in(wrong), None, "{wrong}");
    }
    assert_eq!(samples::number_in(&(address(41) + "x")), None);
}

#[tokio::test]
async fn has_every_kind_of_file_and_a_large_one() {
    let client = Client::new();
    let (_, every) = client.get::<Files>(&files(42)).await;
    let why = |why| every.files.iter().any(|file| file.no_diff == Some(why));
    assert!(why(NoDiff::Binary) && why(NoDiff::TooLarge));

    let (_, large) = client.get::<Files>(&files(43)).await;
    let changed: u32 = large
        .files
        .iter()
        .map(|file| file.added.unwrap() + file.removed.unwrap())
        .sum();
    assert_eq!((large.files.len(), changed), (300, 20_000));
}

#[tokio::test]
async fn fails_as_the_contract_says() {
    let client = Client::new();
    let (status, _) = client.get::<Error>(&review(999)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = client.get::<Error>("/review/v1/review?url=nonsense").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = client.get::<Error>(&review(47)).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
}

#[tokio::test]
async fn an_account_is_connected_for_its_user_only() {
    let client = Client::new();
    let (status, error) = client.get::<Error>(&files(44)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(error.connect.as_deref(), Some("/connect"));

    client
        .send("PUT", "/api/account", &[("x-brxsys-user", "2")])
        .await;
    assert_eq!(client.get::<Error>(&files(44)).await.0, status);
    client
        .send("PUT", "/api/account", &[("x-brxsys-user", "1")])
        .await;
    assert_eq!(client.get::<Files>(&files(44)).await.0, StatusCode::OK);
    client
        .send("DELETE", "/api/account", &[("x-brxsys-user", "1")])
        .await;
    assert_eq!(client.get::<Error>(&files(44)).await.0, status);
}

#[tokio::test]
async fn the_commits_together_change_what_the_merge_request_does() {
    let client = Client::new();
    for number in [41, 42, 43, 45, 49] {
        let (_, all) = client.get::<Files>(&files(number)).await;
        let (_, listed) = client.get::<Commits>(&commits(number)).await;
        let mut changed = vec![];
        for listed in listed.commits {
            let (_, alone) = client.get::<Commit>(&commit(number, &listed.id)).await;
            assert_eq!(alone, listed);
            let (_, found) = client.get::<Files>(&commit_files(number, &listed.id)).await;
            assert_eq!(found.version, listed.id);
            let added = found.files.iter().filter_map(|file| file.added).sum();
            assert_eq!(listed.added, Some(added));
            changed.extend(found.files);
        }
        assert_eq!(changed, all.files, "!{number}");
    }
}

#[tokio::test]
async fn has_a_merge_request_with_over_100_commits_each_with_its_own_id() {
    let (_, many) = Client::new().get::<Commits>(&commits(49)).await;
    let mut ids: Vec<_> = many.commits.iter().map(|commit| &commit.id[..8]).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 120);
}

#[tokio::test]
async fn a_commit_that_isnt_there_is_missing() {
    let client = Client::new();
    for path in [commit(41, "gone"), commit_files(41, "gone")] {
        assert_eq!(client.get::<Error>(&path).await.0, StatusCode::NOT_FOUND);
    }
}
