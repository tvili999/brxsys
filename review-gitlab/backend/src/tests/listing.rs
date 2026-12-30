use axum::http::{Method, StatusCode};
use brxsys_review_provider_api::{Reviews, State};
use serde_json::{Value, json};

use super::{ANNA, BEN, World, arrived, control, fail, mock};

const SHOP: &str = "example/platform/web/shop";
const MONOREPO: &str = "example/platform/monorepo";

async fn ask(world: &World, user: &str, project: &str, rest: &str) -> (StatusCode, Value) {
    let path = format!("/review/v1/reviews?url={project}&{rest}");
    world.get(user, &path).await
}

async fn list(world: &World, project: &str, rest: &str) -> Reviews {
    let (status, answer) = ask(world, ANNA, project, rest).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    serde_json::from_value(answer).unwrap()
}

fn numbers(found: &Reviews) -> Vec<&str> {
    let reviews = found.reviews.iter();
    reviews.map(|review| review.number.as_str()).collect()
}

#[tokio::test]
async fn lists_the_merge_requests_in_each_state() {
    let gitlab = mock("gitlab").await;
    let world = World::connected(&gitlab).await;
    let shop = format!("{gitlab}{SHOP}");
    let open = list(&world, &shop, "state=open").await;
    assert_eq!((open.reviews.len(), &open.next), (4, &None));
    assert!(
        open.reviews
            .is_sorted_by(|a, b| a.updated_at >= b.updated_at)
    );
    let basket = open.reviews.iter().find(|it| it.number == "!1").unwrap();
    assert_eq!(basket.title, "Show the delivery date in the basket");
    assert_eq!(basket.url, format!("{shop}/-/merge_requests/1"));
    assert_eq!(
        (basket.author.as_str(), basket.comments),
        ("Anna Example", Some(8))
    );
    let branches = (basket.source_branch.as_str(), basket.target_branch.as_str());
    assert_eq!(
        (branches, basket.state),
        (("feature-1", "main"), State::Open)
    );

    let merged = list(&world, &shop, "state=merged").await;
    assert_eq!(
        (numbers(&merged), merged.reviews[0].state),
        (vec!["!4"], State::Merged)
    );
    let closed = list(&world, &shop, "state=closed").await;
    assert_eq!(
        (numbers(&closed), closed.reviews[0].state),
        (vec!["!6"], State::Closed)
    );

    let api = format!("{gitlab}example/platform/api");
    let (_, drafts) = ask(&world, BEN, &api, "state=open").await;
    assert_eq!(drafts["reviews"][0]["state"], "draft");
}

#[tokio::test]
async fn gitlab_does_the_search() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let shop = format!("{gitlab}{SHOP}");
    for (search, found) in [
        ("weekends", vec!["!1"]),
        ("%20CATALOG%20", vec!["!3"]),
        ("%26state%3Dall", vec![]),
    ] {
        let listed = list(&world, &shop, &format!("state=open&search={search}")).await;
        assert_eq!(numbers(&listed), found, "{search}");
    }
}

#[tokio::test]
async fn hundreds_come_in_pages_of_one_request_each() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let monorepo = format!("{gitlab}{MONOREPO}");
    let before = arrived(&gitlab).await.len();
    let mut all = vec![];
    let mut rest = "state=merged".to_owned();
    let mut pages = 0;
    loop {
        let page = list(&world, &monorepo, &rest).await;
        pages += 1;
        all.extend(page.reviews);
        let Some(next) = page.next else { break };
        rest = format!("state=merged&page={next}");
    }
    assert_eq!(arrived(&gitlab).await.len(), before + pages);
    assert_eq!(pages, all.len().div_ceil(50));
    assert!(all.len() > 200);
    assert!(all.is_sorted_by(|a, b| a.updated_at >= b.updated_at));
    all.sort_by(|a, b| a.url.cmp(&b.url));
    all.dedup_by(|a, b| a.url == b.url);
    assert!(all.len() > 200);
}

#[tokio::test]
async fn a_renamed_projects_merge_requests_have_their_new_address() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let renaming = json!({ "path": "example/store" });
    control(&gitlab, Method::PUT, "projects/101", renaming).await;
    let merged = list(&world, &format!("{gitlab}{SHOP}"), "state=merged").await;
    let url = format!("{gitlab}example/store/-/merge_requests/4");
    assert_eq!(merged.reviews[0].url, url);
}

#[tokio::test]
async fn says_why_there_are_none() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let empty = format!("{gitlab}example/platform/empty");
    assert_eq!(list(&world, &empty, "state=open").await.reviews, []);

    let api = format!("{gitlab}example/platform/api");
    let (hidden, answer) = ask(&world, ANNA, &api, "state=open").await;
    assert_eq!(hidden, StatusCode::NOT_FOUND);
    let error = answer["error"].as_str().unwrap();
    assert!(error.contains("no project example/platform/api"), "{error}");
    for wrong in ["state=all", "", "state=open&page=0", "state=open&page=x"] {
        let (status, _) = ask(&world, ANNA, &empty, wrong).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{wrong}");
    }
    let (status, answer) = ask(&world, "3", &empty, "state=open").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(answer["connect"], "/connect?server=1");

    fail(&gitlab, json!({ "kind": "error", "status": 503 })).await;
    let (status, _) = ask(&world, ANNA, &empty, "state=open").await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
}
