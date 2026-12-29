use std::time::{Duration, Instant};

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use super::{ANNA, LIMITS, SHOP, World, arrived, control, fail, mock};

/// The failure's status and sentence, for a merge request's review.
async fn says(world: &World, url: &str) -> (StatusCode, String) {
    let (status, answer) = world.review(ANNA, url).await;
    assert!(answer["connect"].is_null());
    (
        status,
        answer["error"].as_str().unwrap_or_default().to_owned(),
    )
}

#[tokio::test]
async fn short_problems_pass_by_themselves() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let url = format!("{gitlab}{SHOP}");
    for failure in [
        json!({ "kind": "error", "status": 502, "times": 2 }),
        json!({ "kind": "error", "status": 500, "times": 3 }),
        json!({ "kind": "error", "status": 429, "times": 2 }),
        json!({ "kind": "no_answer", "times": 1 }),
        json!({ "kind": "rate_limit", "seconds": 1, "times": 1 }),
    ] {
        fail(&gitlab, failure.clone()).await;
        assert_eq!(
            world.review(ANNA, &url).await.0,
            StatusCode::OK,
            "{failure}"
        );
        control(&gitlab, Method::DELETE, "failures", Value::Null).await;
    }
}

#[tokio::test]
async fn lasting_problems_are_said_in_time() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let url = format!("{gitlab}{SHOP}");
    for (failure, status, words) in [
        (
            json!({ "kind": "error", "status": 503 }),
            502,
            "a problem of its own (error 503)",
        ),
        (
            json!({ "kind": "error", "status": 500 }),
            502,
            "a problem of its own (error 500)",
        ),
        (
            json!({ "kind": "error", "status": 403 }),
            403,
            "doesn’t let your account",
        ),
        (json!({ "kind": "error", "status": 418 }), 502, "error 418"),
        (json!({ "kind": "no_answer" }), 504, "didn’t answer in time"),
        (
            json!({ "kind": "delay", "seconds": 9 }),
            504,
            "didn’t answer in time",
        ),
        (
            json!({ "kind": "rate_limit", "seconds": 600 }),
            429,
            "Try again in 10 minutes",
        ),
    ] {
        fail(&gitlab, failure.clone()).await;
        let since = Instant::now();
        let (answered, error) = says(&world, &url).await;
        assert_eq!(answered.as_u16(), status, "{failure}: {error}");
        assert!(error.contains(words), "{failure}: {error}");
        assert!(
            since.elapsed() < LIMITS.total + Duration::from_millis(500),
            "{failure}"
        );
        control(&gitlab, Method::DELETE, "failures", Value::Null).await;
    }
}

#[tokio::test]
async fn a_long_read_ends_in_time() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    // Each of its answers is in time, but together they aren't.
    fail(&gitlab, json!({ "kind": "delay", "seconds": 0.3 })).await;
    fail(
        &gitlab,
        json!({ "kind": "error", "status": 500, "path": "page=4" }),
    )
    .await;
    let url = format!("{gitlab}example/platform/web/shop/-/merge_requests/3");
    let since = Instant::now();
    world.files(ANNA, &url, "").await;
    assert!(since.elapsed() < LIMITS.total + Duration::from_millis(500));
}

#[tokio::test]
async fn a_token_that_ended_asks_for_another() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let url = format!("{gitlab}{SHOP}");
    // The mock's tokens don't change, so the answers do.
    fail(&gitlab, json!({ "kind": "error", "status": 401 })).await;
    for path in ["review", "files"] {
        let (status, answer) = world
            .get(ANNA, &format!("/review/v1/{path}?url={url}"))
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(answer["connect"], "/connect?server=1&why=unknown");
    }
    // It isn't asked again and again.
    let asked = arrived(&gitlab).await;
    assert_eq!(asked.iter().filter(|it| it["status"] == 401).count(), 2);
}

#[tokio::test]
async fn addresses_that_lead_nowhere_are_said() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let (status, error) = says(&world, &format!("{gitlab}example/platform")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        error.contains("isn’t the address of a merge request"),
        "{error}"
    );
    let (status, error) = says(&world, &format!("https://git.example.org/{SHOP}")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(error.contains("No GitLab server is set up"), "{error}");
    let before = arrived(&gitlab).await.len();
    let (status, _) = says(
        &world,
        &format!("{gitlab}example/platform/web/shop/-/merge_requests/99"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(arrived(&gitlab).await.len(), before + 1);
}

#[tokio::test]
async fn a_request_without_an_address_is_refused_in_a_sentence() {
    let world = World::new().await;
    for query in ["", "?url=a&url=b"] {
        let (status, answer) = world.get(ANNA, &format!("/review/v1/review{query}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(answer["error"].is_string(), "{query}");
    }
}
