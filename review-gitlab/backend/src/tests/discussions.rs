use serde_json::{Value, json};

use super::{ANNA, BEN, SHOP, World, mock};

impl World {
    async fn discussions(&self, user: &str, url: &str) -> Value {
        let path = format!("/review/v1/discussions?url={url}");
        let (status, answer) = self.get(user, &path).await;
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
