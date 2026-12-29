use std::time::{Duration, Instant};

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use super::{ANNA, BEN, LIMITS, SHOP, World, arrived, control, fail, mock};

const SUMMARY: &str = "src/basket/summary.ts";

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

    /// With the version, so that the same place can be given again.
    async fn place(&self, url: &str, start: (&str, u32), end: (&str, u32)) -> Value {
        let line = |(side, line): (&str, u32)| json!({ "side": side, "line": line });
        json!({
            "version": self.review(ANNA, url).await.1["version"],
            "old_path": SUMMARY, "new_path": SUMMARY,
            "lines": { "start": line(start), "end": line(end) },
        })
    }

    async fn start(&self, user: &str, url: &str, place: Value, body: &str) -> (u16, Value) {
        let body = json!({ "place": place, "body": body });
        let path = format!(" {url}");
        self.talk(user, Method::POST, &path, body).await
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

/// Numbers of a removed, an added and an unchanged line in the sample.
async fn lines_of_each_kind(world: &World, url: &str) -> [(&'static str, u32); 3] {
    let files = world.files(ANNA, url, "").await.1;
    let mut files = files["files"].as_array().unwrap().iter();
    let file = files.find(|file| file["new_path"] == SUMMARY).unwrap();
    let mut diff = file["diff"].as_str().unwrap().lines();
    let head = diff.next().unwrap();
    let first = head.split(['-', ',']).nth(1).unwrap().parse().unwrap();
    let (mut old, mut new) = (first, first);
    let mut found = [("old", 0), ("new", 0), ("new", 0)];
    for line in diff.take_while(|line| !line.starts_with("@@")) {
        let kind = line.chars().next().unwrap();
        match kind {
            '-' => found[0].1 = old,
            '+' => found[1].1 = new,
            _ => found[2].1 = new,
        }
        old += u32::from(kind != '+');
        new += u32::from(kind != '-');
    }
    assert!(found.iter().all(|(_, line)| *line > 0), "{found:?}");
    found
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
async fn starts_on_every_kind_of_line_and_on_the_whole() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let url = format!("{gitlab}{SHOP}");
    let [removed, added, unchanged] = lines_of_each_kind(&world, &url).await;
    for (text, start, end) in [
        ("On a removed line", removed, removed),
        ("On an added line", added, added),
        ("On an unchanged line", unchanged, unchanged),
        ("On several lines", removed, added),
        ("Where the diff shows nothing", ("new", 1), ("new", 1)),
    ] {
        let place = world.place(&url, start, end).await;
        let (status, started) = world.start(BEN, &url, place.clone(), text).await;
        assert_eq!(status, 201, "{text}: {started}");
        let all = world.discussions(ANNA, &url).await;
        let found = with_text(&all, text);
        assert_eq!(found.len(), 1, "{text}");
        assert_eq!(found[0]["place"], place, "{text}");
        assert_eq!(started["place"], place, "{text}");
        assert_eq!(found[0]["comments"][0]["author"], "Ben Example");
    }
    let (status, _) = world.start(ANNA, &url, Value::Null, "On the whole").await;
    assert_eq!(status, 201);
    let all = world.discussions(BEN, &url).await;
    assert!(with_text(&all, "On the whole")[0]["place"].is_null());

    for (start, body) in [(("new", 9000), "x"), (("new", 0), "x"), (added, " \n")] {
        let place = world.place(&url, start, start).await;
        let (status, answer) = world.start(ANNA, &url, place, body).await;
        assert!((400..=409).contains(&status), "{start:?}: {answer}");
        assert!(answer["error"].is_string() && answer["unsure"].is_null());
    }
}

#[tokio::test]
async fn a_file_without_its_diff_takes_comments_only_as_a_whole() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let url = format!("{gitlab}example/platform/web/shop/-/merge_requests/3");
    let files = world.files(ANNA, &url, "").await.1;
    let mut all = files["files"].as_array().unwrap().iter();
    let file = all.find(|file| file["no_diff"] == "too_large").unwrap();
    let mut place = json!({
        "version": files["version"], "old_path": file["old_path"], "new_path": file["new_path"],
    });
    let (status, answer) = world.start(ANNA, &url, place.clone(), "Whole").await;
    assert_eq!((status, &answer["place"]), (201, &place));
    let line = json!({ "side": "new", "line": 1 });
    place["lines"] = json!({ "start": line, "end": line });
    let (status, answer) = world.start(ANNA, &url, place, "Line").await;
    assert_eq!(status, 409, "{answer}");
    assert!(answer["unsure"].is_null());
}

#[tokio::test]
async fn a_comment_goes_to_the_version_it_was_written_on() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let url = format!("{gitlab}{SHOP}");
    let [_, added, _] = lines_of_each_kind(&world, &url).await;
    let place = world.place(&url, added, added).await;
    let (_, moves) = world.start(ANNA, &url, place.clone(), "Moves").await;
    let push = "projects/101/merge_requests/1/push";
    let changed = json!({ "change_lines": [{ "path": SUMMARY, "new_line": added.1 }] });
    control(&gitlab, Method::POST, push, changed).await;

    let (status, late) = world.start(ANNA, &url, place.clone(), "Late").await;
    assert_eq!((status, &late["outdated"]), (201, &json!(true)));
    let all = world.discussions(ANNA, &url).await;
    for text in ["Moves", "Late"] {
        let found = with_text(&all, text)[0];
        assert_eq!(
            (&found["place"], &found["outdated"]),
            (&place, &json!(true))
        );
        // Without the note that GitLab adds to it.
        assert_eq!(found["comments"].as_array().unwrap().len(), 1);
    }
    assert_eq!(moves["outdated"], false);
    let gone = json!({ "version": "a-b-c", "old_path": SUMMARY, "new_path": SUMMARY });
    assert_eq!(world.start(ANNA, &url, gone, "x").await.0, 409);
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
    assert_eq!(world.start(BEN, &locked, Value::Null, "x").await.0, 403);
    let answer = world.discussions(ANNA, &locked).await;
    assert_eq!(answer["may"], json!({ "comment": true, "resolve": true }));
    let open = format!("{gitlab}example/handbook/-/merge_requests/1");
    let answer = world.discussions(BEN, &open).await;
    assert_eq!(answer["may"], json!({ "comment": true, "resolve": false }));
}

#[tokio::test]
async fn nothing_is_written_twice() {
    let gitlab = mock("").await;
    let world = World::connected(&gitlab).await;
    let url = format!("{gitlab}{SHOP}");
    let write = |kind: &str, more: Value| {
        let mut failure = json!({ "kind": kind, "method": "POST" });
        failure
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        failure
    };
    for (at, (failure, status, unsure, saved)) in [
        // Carried out, but the answer is late.
        (write("delay", json!({ "seconds": 9 })), 504, true, 1),
        (write("no_answer", json!({})), 504, true, 0),
        (write("error", json!({ "status": 502 })), 502, true, 0),
        (write("error", json!({ "status": 500 })), 502, true, 0),
        (write("error", json!({ "status": 403 })), 403, false, 0),
        (
            write("rate_limit", json!({ "seconds": 600 })),
            429,
            false,
            0,
        ),
        // It surely wasn't carried out, so it's tried again.
        (
            write("error", json!({ "status": 429, "times": 2 })),
            201,
            false,
            1,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        fail(&gitlab, failure.clone()).await;
        control(&gitlab, Method::DELETE, "requests", Value::Null).await;
        let since = Instant::now();
        let text = format!("Comment {at}");
        let (answered, answer) = world.start(ANNA, &url, Value::Null, &text).await;
        assert_eq!(answered, status, "{failure}: {answer}");
        assert_eq!(answer["unsure"] == json!(true), unsure, "{failure}");
        assert!(since.elapsed() < LIMITS.total + Duration::from_millis(500));
        let sent = arrived(&gitlab).await;
        let sent = sent.iter().filter(|it| it["method"] == "POST").count();
        assert!(!unsure || sent == 1, "{failure}: sent {sent} times");
        control(&gitlab, Method::DELETE, "failures", Value::Null).await;
        let all = world.discussions(ANNA, &url).await;
        assert_eq!(with_text(&all, &text).len(), saved, "{failure}");
    }
    let again = format!("{url}&key=k1");
    for status in [201, 409] {
        let (answered, _) = world.start(ANNA, &again, Value::Null, "Again").await;
        assert_eq!(answered, status);
    }
    let all = world.discussions(ANNA, &url).await;
    assert_eq!(with_text(&all, "Again").len(), 1);
    // After a refusal the same key can be used, but not after an answer that says nothing.
    for (key, failure, statuses) in [("k2", 403, [403, 201]), ("k3", 502, [502, 409])] {
        let more = json!({ "status": failure, "times": 1 });
        fail(&gitlab, write("error", more)).await;
        for status in statuses {
            let url = format!("{url}&key={key}");
            let (answered, _) = world.start(ANNA, &url, Value::Null, key).await;
            assert_eq!(answered, status, "{key}");
        }
    }
    // What's asked before it is written fails surely.
    fail(
        &gitlab,
        json!({ "kind": "error", "status": 502, "method": "GET" }),
    )
    .await;
    let (status, answer) = world.start(ANNA, &url, Value::Null, "x").await;
    assert_eq!(status, StatusCode::BAD_GATEWAY.as_u16());
    assert!(answer["unsure"].is_null());
}
