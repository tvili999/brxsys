use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use axum::{
    Json, Router,
    extract::Query,
    http::{Method, StatusCode},
    routing::get,
};
use brxsys_review_provider_api::{Change, File, Files, NoDiff, Review, State};
use serde_json::{Value, json};

use super::{ANNA, BEN, SHOP, World, arrived, control, fail, mock, serve};

fn files(answer: Value) -> Files {
    serde_json::from_value(answer).unwrap()
}

fn named<'a>(files: &'a Files, path: &str) -> &'a File {
    files
        .files
        .iter()
        .find(|file| file.new_path == path)
        .unwrap()
}

#[tokio::test]
async fn gives_the_merge_request_and_its_files() {
    let gitlab = mock("gitlab").await;
    let world = World::connected(&gitlab).await;
    let url = format!("{gitlab}{SHOP}");
    let (status, answer) = world
        .review(ANNA, &format!("{url}/diffs%3Fview=inline%23note_7"))
        .await;
    assert_eq!(status, StatusCode::OK);
    let review: Review = serde_json::from_value(answer).unwrap();
    assert_eq!(review.title, "Show the delivery date in the basket");
    assert_eq!(
        (review.number.as_str(), review.author.as_str()),
        ("!1", "Anna Example")
    );
    assert_eq!((review.state, &review.url), (State::Open, &url));

    let found = files(world.files(ANNA, &url, &review.version).await.1);
    assert_eq!((&found.version, found.incomplete), (&review.version, false));
    let summary = named(&found, "src/basket/summary.ts");
    assert_eq!(summary.change, Change::Changed);
    let diff = summary.diff.as_deref().unwrap();
    assert!(diff.starts_with("@@ "), "{diff}");
    let lines = |sign| diff.lines().filter(|line| line.starts_with(sign)).count() as u32;
    assert_eq!(
        (summary.added, summary.removed),
        (Some(lines('+')), Some(lines('-')))
    );
    for kind in [Change::Added, Change::Deleted, Change::Renamed] {
        assert!(
            found.files.iter().any(|file| file.change == kind),
            "{kind:?}"
        );
    }
    let binary = found
        .files
        .iter()
        .find(|file| file.no_diff.is_some())
        .unwrap();
    assert_eq!(
        (binary.no_diff, &binary.diff, binary.added),
        (Some(NoDiff::Binary), &None, None)
    );
    assert!(found.files.iter().any(|file| file.generated));
}

#[tokio::test]
async fn reads_all_the_pages() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let url = format!("{gitlab}example/platform/web/shop/-/merge_requests/3");
    let found = files(world.files(ANNA, &url, "").await.1);
    assert_eq!(found.files.len(), 320);
    let mut paths: Vec<_> = found.files.iter().map(|file| &file.new_path).collect();
    paths.sort();
    paths.dedup();
    assert_eq!(paths.len(), 320);
    let too_large = found
        .files
        .iter()
        .filter(|file| file.no_diff == Some(NoDiff::TooLarge));
    assert!(too_large.count() > 1);
    let pages = arrived(&gitlab).await;
    let pages = pages
        .iter()
        .filter(|it| it["path"].as_str().unwrap().contains("/diffs"));
    assert_eq!(pages.count(), 4);

    let url = format!("{gitlab}example/platform/web/shop/-/merge_requests/2");
    assert!(files(world.files(ANNA, &url, "").await.1).files.is_empty());
}

#[tokio::test]
async fn gives_the_version_that_was_asked_for() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let url = format!("{gitlab}{SHOP}");
    let version = world.review(ANNA, &url).await.1["version"].clone();
    let version = version.as_str().unwrap();
    let before = files(world.files(ANNA, &url, version).await.1);

    let push = json!({ "files": { "docs/new.md": "New\n" } });
    control(
        &gitlab,
        Method::POST,
        "projects/101/merge_requests/1/push",
        push,
    )
    .await;
    assert_eq!(files(world.files(ANNA, &url, version).await.1), before);
    let newest = files(world.files(ANNA, &url, "gone").await.1);
    assert_eq!(
        newest.version,
        world.review(ANNA, &url).await.1["version"]
            .as_str()
            .unwrap()
    );
    named(&newest, "docs/new.md");
}

#[tokio::test]
async fn a_push_between_the_pages_doesnt_mix_versions() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let url = format!("{gitlab}{SHOP}");
    let before = files(world.files(ANNA, &url, "").await.1);
    let slow = json!({ "kind": "delay", "seconds": 0.2, "path": "/diffs", "times": 1 });
    fail(&gitlab, slow).await;
    let push = async {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let push = json!({ "files": { "docs/new.md": "New\n" } });
        control(
            &gitlab,
            Method::POST,
            "projects/101/merge_requests/1/push",
            push,
        )
        .await;
    };
    let ((_, found), ()) = tokio::join!(world.files(ANNA, &url, &before.version), push);
    assert_eq!(files(found), before);
    let asked = arrived(&gitlab).await;
    assert!(asked[0]["path"].as_str().unwrap().contains("/versions/"));
}

#[tokio::test]
async fn everyone_sees_what_their_own_token_may() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let url = format!("{gitlab}example/platform/api/-/merge_requests/1");
    let (status, review) = world.review(BEN, &url).await;
    assert_eq!(
        (status, &review["state"]),
        (StatusCode::OK, &json!("draft"))
    );
    // Not there and not hers to see are the same.
    for path in ["review", "files"] {
        let hidden = world
            .get(ANNA, &format!("/review/v1/{path}?url={url}"))
            .await;
        assert_eq!(hidden.0, StatusCode::NOT_FOUND);
        let (status, missing) = world
            .get(BEN, &format!("/review/v1/{path}?url={url}9"))
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let error = |answer: &Value| answer["error"].as_str().unwrap().replace("!19", "!1");
        assert_eq!(error(&hidden.1), error(&missing));
    }
    let merged = format!("{gitlab}example/platform/web/shop/-/merge_requests/4");
    assert_eq!(world.review(ANNA, &merged).await.1["state"], "merged");
}

#[tokio::test]
async fn a_list_that_doesnt_end_is_too_large() {
    let asked = Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    let endless = serve(|_| {
        let versions = "/api/v4/projects/{project}/merge_requests/1/versions";
        let page = async move |Query(query): Query<HashMap<String, usize>>| {
            count.fetch_add(1, Ordering::Relaxed);
            let next = (query["page"] + 1).to_string();
            ([("x-next-page", next)], Json(json!([{ "id": 1 }])))
        };
        Router::new()
            .route(
                "/api/v4/user",
                get(async || Json(json!({ "id": 11, "username": "anna", "name": "Anna" }))),
            )
            .route(
                "/api/v4/personal_access_tokens/self",
                get(async || Json(json!({ "scopes": ["api"] }))),
            )
            .route(versions, get(page))
    })
    .await;
    let world = World::new().await;
    world.add(&endless).await;
    let (status, _) = world.connect(ANNA, &endless, "mock-anna").await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let url = format!("{endless}a/b/-/merge_requests/1");
    let (status, answer) = world.files(ANNA, &url, "").await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    let error = answer["error"].as_str().unwrap();
    assert!(error.contains("more than can be shown"), "{error}");
    assert_eq!(asked.load(Ordering::Relaxed), 100);
}
