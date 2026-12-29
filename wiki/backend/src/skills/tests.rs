use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode},
};
use serde_json::{Value, json};
use tower::ServiceExt;

use super::*;
use crate::{
    AppState,
    events::Events,
    search::{Providers, Search},
};

async fn send(app: &Router, method: Method, path: &str, body: Option<Value>) -> (StatusCode, String) {
    // As the agent's `brx_request` sends it.
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header("x-brxsys-user", "1")
        .header("x-brxsys-username", "alice")
        .header("x-brxsys-source-pkg", "agent")
        .header("x-brxsys-session", "7")
        .header("content-type", "application/json")
        .body(body.map_or_else(Body::empty, |body| Body::from(body.to_string())))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, String::from_utf8(body.to_vec()).unwrap())
}

/// A wiki with what the skills' examples are about: page 41 at version 7 with a text to replace,
/// page 12 to put things under, and page 52, deleted. Page 41 has threads 1 to 3.
async fn wiki(dir: &tempfile::TempDir) -> Router {
    let state = AppState {
        db: crate::db::open(&dir.path().join("wiki.db")).await.unwrap(),
        events: Events::new(),
        data_dir: dir.path().to_path_buf().into(),
        search: Search::new(Providers::new(None)),
    };
    let app = crate::app(state, None);
    let ok = async |method, path: &str, body| {
        let (status, answer) = send(&app, method, path, body).await;
        assert!(status.is_success(), "{path}: {answer}");
    };
    for number in 1..=52 {
        let page = json!({ "title": format!("Page {number}") });
        ok(Method::POST, "/api/pages", Some(page)).await;
    }
    for version in 1..7 {
        let content = format!("Edit {version}. After changing one, recreate the container.");
        let edit = json!({ "version": version, "content": content });
        ok(Method::PATCH, "/api/pages/41", Some(edit)).await;
    }
    ok(Method::DELETE, "/api/pages/52", None).await;
    for number in 1..=3 {
        let thread = json!({ "quote": "recreate the container", "body": format!("Why {number}?") });
        ok(Method::POST, "/api/pages/41/threads", Some(thread)).await;
    }
    app
}

#[tokio::test]
async fn serves_the_skills_with_frontmatter_and_the_package_name() {
    let app = router();
    let (status, listed) = send(&app, Method::GET, "/ai/v1/skills", None).await;
    assert_eq!(status, StatusCode::OK);
    let listed: Vec<SkillSummary> = serde_json::from_str(&listed).unwrap();
    let names: Vec<String> = listed.iter().map(|skill| skill.name.clone()).collect();
    assert_eq!(names, ["using", "memory", "writing"]);
    let pinned = listed.iter().filter(|skill| skill.pinned);
    let pinned: Vec<&str> = pinned.map(|skill| skill.name.as_str()).collect();
    assert_eq!(pinned, ["using", "memory"]);
    assert!(listed[0].description.contains(" wiki_search: "));
    for skill in listed {
        // The agent leaves out a skill with a longer one.
        assert!(skill.description.chars().count() <= 1024, "{}", skill.name);
        let path = format!("/ai/v1/skills/{}/SKILL.md", skill.name);
        let (status, text) = send(&app, Method::GET, &path, None).await;
        assert_eq!(status, StatusCode::OK);
        assert!(text.starts_with(&format!("---\nname: {}\ndescription: \"", skill.name)));
        assert!(!text.contains("{{"), "{}", skill.name);
        // How to link a page.
        assert!(skill.name == "memory" || text.contains("](/pages/wiki/#/page/41?at="));
        // They're one set: each points to the others.
        for other in names.iter().filter(|name| **name != skill.name) {
            assert!(text.contains(&format!("`wiki/{other}`")), "{} to {other}", skill.name);
        }
    }
    for path in ["/ai/v1/skills/nope/SKILL.md", "/ai/v1/skills/using/nope.md"] {
        let (status, _) = send(&app, Method::GET, path, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
}

/// Every `http` block of the skills works as written, each on a wiki of its own.
#[tokio::test]
async fn the_examples_work() {
    for skill in SKILLS {
        let mut ran = 0;
        for block in skill.body.split("```http\n").skip(1) {
            let (example, _) = block.split_once("```").unwrap();
            let (call, body) = example.split_once('\n').unwrap();
            let (method, path) = call.split_once(' ').unwrap();
            let body = Some(body.trim())
                .filter(|body| !body.is_empty())
                .map(|body| serde_json::from_str(body).unwrap_or_else(|err| panic!("{call}: {err}")));
            let dir = tempfile::tempdir().unwrap();
            let app = wiki(&dir).await;
            let (status, answer) = send(&app, method.parse().unwrap(), path, body).await;
            assert!(status.is_success(), "{}: {call}: {status} {answer}", skill.name);
            ran += 1;
        }
        assert!(ran > 0, "{}", skill.name);
    }
}
