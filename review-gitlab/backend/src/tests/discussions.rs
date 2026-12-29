use axum::http::Method;
use serde_json::{Value, json};

use super::{ANNA, BEN, SHOP, World, mock};

impl World {
    async fn talk(&self, user: &str, method: Method, path: &str, body: Value) -> (u16, Value) {
        let (path, url) = path.split_once(' ').unwrap();
        let mut path = format!("/review/v1/discussions{path}?url={url}");
        if method == Method::POST && !path.contains("&key=") {
            use std::sync::atomic::{AtomicU32, Ordering};
            static LAST: AtomicU32 = AtomicU32::new(0);
            path += &format!("&key=new{}", LAST.fetch_add(1, Ordering::Relaxed));
        }
        let (status, answer) = self.call(user, method, &path, body).await;
        (status.as_u16(), answer)
    }

    async fn discussions(&self, user: &str, url: &str) -> Value {
        let path = format!(" {url}");
        let (status, answer) = self.talk(user, Method::GET, &path, Value::Null).await;
        assert_eq!(status, 200, "{answer}");
        answer
    }
}

/// The discussions that have a comment with the text.
fn with_text<'a>(answer: &'a Value, text: &str) -> Vec<&'a Value> {
    let all = answer["discussions"].as_array().unwrap().iter();
    all.filter(|it| {
        let mut comments = it["comments"].as_array().unwrap().iter();
        comments.any(|comment| comment["body"] == text)
    })
    .collect()
}

#[tokio::test]
async fn gives_the_discussions_with_their_places() {
    let gitlab = mock("gitlab").await;
    let world = World::connected(&gitlab).await;
    let url = format!("{gitlab}{SHOP}");
    let answer = world.discussions(ANNA, &url).await;
    assert_eq!(answer["me"], "Anna Example");
    assert_eq!(answer["may"], json!({ "comment": true, "resolve": true }));
    assert_eq!(answer["base"], format!("{gitlab}example/platform/web/shop"));
    // Without what GitLab itself noted.
    let all = answer["discussions"].as_array().unwrap();
    assert_eq!(all.len(), 6);
    let version = &world.review(ANNA, &url).await.1["version"];
    let one = |text| with_text(&answer, text)[0];

    let comment = one("Nice, I missed this.");
    assert_eq!(comment["resolvable"], false);
    assert!(comment["place"].is_null());
    let outdated = one("Give this number a name.");
    assert_eq!(outdated["outdated"], true);
    assert_ne!(&outdated["place"]["version"], version);
    let resolved = one("No.");
    assert_eq!(resolved["resolved"], true);
    assert_eq!(resolved["comments"][1]["mine"], true);
    assert_eq!(resolved["comments"][0]["author"], "Ben Example");
    let several = one("Holidays are missing here.");
    let place = &several["place"];
    assert_eq!(
        (&several["outdated"], &place["version"]),
        (&json!(false), version)
    );
    assert_ne!(place["lines"]["start"], place["lines"]["end"]);

    let many = format!("{gitlab}example/platform/web/shop/-/merge_requests/3");
    let answer = world.discussions(ANNA, &many).await;
    assert_eq!(answer["discussions"].as_array().unwrap().len(), 130);
}

#[tokio::test]
async fn answers_resolves_changes_and_deletes() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let url = format!("{gitlab}{SHOP}");
    let all = world.discussions(BEN, &url).await;
    let thread = with_text(&all, "What do we show for orders **abroad**?")[0];
    let id = thread["id"].as_str().unwrap();
    let own = |user: &'static str, method, path: String, body| {
        let path = format!("/{id}{path} {url}");
        let world = &world;
        async move { world.talk(user, method, &path, body).await }
    };
    let text = |text| json!({ "body": text });
    let (status, reply) = own(ANNA, Method::POST, "/comments".into(), text("Because")).await;
    assert_eq!((status, &reply["mine"]), (201, &json!(true)));
    let comment = format!("/comments/{}", reply["id"].as_str().unwrap());
    // Sent again by the browser. Another user can have the same key.
    for (user, status) in [(ANNA, 201), (ANNA, 409), (BEN, 201)] {
        let path = format!("/{id}/comments {url}&key=k1");
        let (answered, answer) = world.talk(user, Method::POST, &path, text("Once")).await;
        assert_eq!(answered, status);
        assert_eq!(answer["unsure"] == json!(true), status == 409);
    }
    for key in [String::new(), "k".repeat(101)] {
        let path = format!("/{id}/comments {url}&key={key}");
        let (status, _) = world.talk(ANNA, Method::POST, &path, text("x")).await;
        assert_eq!(status, 400);
    }
    let (status, edited) = own(ANNA, Method::PUT, comment.clone(), text("Because.")).await;
    assert_eq!((status, &edited["body"]), (200, &json!("Because.")));
    let (status, _) = own(BEN, Method::PUT, comment.clone(), text("No")).await;
    assert_eq!(status, 403);
    for resolved in [true, false] {
        let body = json!({ "resolved": resolved });
        let (status, answer) = own(BEN, Method::PUT, String::new(), body).await;
        assert_eq!((status, &answer["resolved"]), (200, &json!(resolved)));
        assert_eq!(answer["comments"][0]["mine"], true);
    }
    // It's in another discussion, so it stays.
    let other = &with_text(&all, "Nice, I missed this.")[0]["id"];
    let elsewhere = format!("/{}{comment} {url}", other.as_str().unwrap());
    let kept = world.talk(ANNA, Method::DELETE, &elsewhere, Value::Null);
    assert_eq!(kept.await.0, 404);
    let now = world.discussions(ANNA, &url).await;
    assert_eq!(with_text(&now, "Because.").len(), 1);
    // Deleting what's gone already is done too.
    for _ in 0..2 {
        let deleted = own(ANNA, Method::DELETE, comment.clone(), Value::Null).await;
        assert_eq!(deleted.0, 204);
    }
    for path in ["/comments/../..", "/comments/1%2F2", "/comments/abc"] {
        let (status, _) = own(ANNA, Method::DELETE, path.into(), Value::Null).await;
        assert!([400, 404, 405].contains(&status), "{path}: {status}");
    }
    let long = "é".repeat(1_000_001);
    for (path, body) in [("/comments/abc", "x"), (comment.as_str(), long.as_str())] {
        let (status, _) = own(ANNA, Method::PUT, path.into(), text(body)).await;
        assert_eq!(status, 400);
    }
    let (status, answer) = own(ANNA, Method::PUT, comment, text("Late")).await;
    assert_eq!(status, 404);
    let error = answer["error"].as_str().unwrap();
    assert!(error.contains("isn’t there any more"), "{error}");
}

#[tokio::test]
async fn says_what_the_user_may_do() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let locked = format!("{gitlab}example/handbook/-/merge_requests/2");
    let answer = world.discussions(BEN, &locked).await;
    assert_eq!(answer["may"], json!({ "comment": false, "resolve": false }));
    let why = answer["why_not"].as_str().unwrap();
    assert!(why.contains("only members"), "{why}");
    let answer = world.discussions(ANNA, &locked).await;
    assert_eq!(answer["may"], json!({ "comment": true, "resolve": true }));
    let open = format!("{gitlab}example/handbook/-/merge_requests/1");
    let answer = world.discussions(BEN, &open).await;
    assert_eq!(answer["may"], json!({ "comment": true, "resolve": false }));
}
