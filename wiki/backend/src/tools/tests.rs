//! The tool as the agent calls it, through the app's own routes.

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode},
};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::{
    AppState,
    events::Events,
    search::{self, Providers, Search},
};

/// The agent, on its own: it names the user only in the call.
const AGENT: &[(&str, &str)] = &[("x-brxsys-source-pkg", "agent")];
const ALICE: &[(&str, &str)] = &[("x-brxsys-user", "1"), ("x-brxsys-username", "alice")];

struct Wiki {
    app: Router,
    state: AppState,
    _dir: tempfile::TempDir,
}

impl Wiki {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState {
            db: crate::db::open(&dir.path().join("wiki.db")).await.unwrap(),
            events: Events::new(),
            data_dir: dir.path().to_path_buf().into(),
            search: Search::new(Providers::new(None)),
        };
        Self {
            app: crate::app(state.clone(), None),
            state,
            _dir: dir,
        }
    }

    async fn send(
        &self,
        who: &[(&str, &str)],
        method: Method,
        path: &str,
        body: Value,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header("content-type", "application/json");
        for (name, value) in who {
            request = request.header(*name, *value);
        }
        let request = request.body(Body::from(body.to_string())).unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    async fn page(&self, title: &str, content: &str, parent: Option<i64>) -> i64 {
        let page = json!({ "title": title, "content": content, "parent_id": parent });
        let (status, page) = self.send(ALICE, Method::POST, "/api/pages", page).await;
        assert_eq!(status, StatusCode::CREATED);
        page["id"].as_i64().unwrap()
    }

    async fn call(&self, tool: &str, input: Value) -> (StatusCode, Value) {
        let call = json!({ "input": input, "session": "7", "user": 1 });
        let path = format!("/ai/v1/tools/{tool}");
        self.send(AGENT, Method::POST, &path, call).await
    }

    /// What the model reads.
    async fn search(&self, input: Value) -> String {
        search::sync(&self.state).await.unwrap();
        let (status, output) = self.call("search", input).await;
        assert_eq!(status, StatusCode::OK, "{output}");
        assert!(output.get("is_error").is_none());
        assert_eq!(output["content"].as_array().unwrap().len(), 1);
        output["content"][0]["text"].as_str().unwrap().to_owned()
    }
}

#[tokio::test]
async fn lists_the_search_which_needs_no_approval() {
    let wiki = Wiki::new().await;
    let (status, tools) = wiki.send(AGENT, Method::GET, "/ai/v1/tools", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(tools.as_array().unwrap().len(), 1);
    assert_eq!(tools[0]["name"], "search");
    assert!(tools[0].get("requires_approval").is_none());
    assert_eq!(tools[0]["input_schema"]["required"], json!(["query"]));
    let description = tools[0]["description"].as_str().unwrap();
    assert!(description.contains("wiki/reading") && description.contains("wiki/writing"));

    // Not to someone who didn't come through the system.
    let (status, _) = wiki.send(&[], Method::GET, "/ai/v1/tools", Value::Null).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let call = json!({ "input": { "query": "x" }, "session": "7" });
    let (status, _) = wiki.send(&[], Method::POST, "/ai/v1/tools/search", call).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn gives_passages_with_their_page_place_and_link() {
    let wiki = Wiki::new().await;
    let top = wiki.page("Packages", "All about packages.", None).await;
    let content = "The dev client tunnels a package in.\n\n## When labels change\n\n\
                   The labels are read at the start.\n\nRecreate the **container** after a change.";
    let page = wiki.page("Dev tunnels", content, Some(top)).await;

    let text = wiki.search(json!({ "query": "labels container" })).await;
    assert_eq!(
        text,
        format!(
            "1 passage found. This searched by words only, not by meaning (no model is chosen for \
             that in the wiki's settings): other words for the same thing may find more.\n\n\
             1. Dev tunnels > When labels change\n   \
             Page {page}, under Packages\n   \
             Link: /pages/wiki/#/page/{page}?at=when-labels-change\n\n   \
             The labels are read at the start.\n   \
             Recreate the container after a change."
        )
    );
    let text = wiki.search(json!({ "query": "Packages" })).await;
    assert!(text.contains(&format!(
        "1. Packages\n   Page {top}, at the top of the tree\n   Link: /pages/wiki/#/page/{top}\n"
    )));
}

#[tokio::test]
async fn gives_whole_passages_and_as_many_as_asked_for() {
    let wiki = Wiki::new().await;
    // Longer than the wiki's own search shows, with the word at the end.
    let long = format!("{}needle", "some words before it ".repeat(30));
    for number in 0..8 {
        wiki.page(&format!("Page {number}"), &long, None).await;
    }
    let results = |text: &str| text.matches("\n   Link: ").count();
    let text = wiki.search(json!({ "query": "needle" })).await;
    assert_eq!(results(&text), 5);
    assert_eq!(text.matches(&long).count(), 5);
    let text = wiki.search(json!({ "query": "needle", "limit": 2 })).await;
    assert_eq!(results(&text), 2);
    let text = wiki.search(json!({ "query": "needle", "limit": 20 })).await;
    assert_eq!(results(&text), 8);
}

#[tokio::test]
async fn says_when_theres_nothing() {
    let wiki = Wiki::new().await;
    let empty = "Nothing found: the wiki has no pages yet.";
    assert_eq!(wiki.search(json!({ "query": "backups" })).await, empty);

    let page = wiki.page("Garden", "Flowers.", None).await;
    wiki.page("Roses", "Red.", Some(page)).await;
    let text = wiki.search(json!({ "query": "backups" })).await;
    assert!(text.starts_with("Nothing found in the wiki. This searched by words only"));

    // With its last page deleted it's empty again.
    let path = format!("/api/pages/{page}");
    let (status, _) = wiki.send(ALICE, Method::DELETE, &path, Value::Null).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(wiki.search(json!({ "query": "roses" })).await, empty);
}

#[tokio::test]
async fn bad_input_is_refused_with_the_reason() {
    let wiki = Wiki::new().await;
    for (input, why) in [
        (json!({}), "missing field `query`"),
        (json!({ "query": "  " }), "the query is empty"),
        (json!({ "query": 5 }), "invalid type"),
        (json!({ "query": "x", "limit": 0 }), "from 1 to 20"),
        (json!({ "query": "x", "limit": 21 }), "from 1 to 20"),
        (json!({ "query": "x", "limit": -1 }), "invalid value"),
        (json!({ "query": "x", "page": 1 }), "unknown field `page`"),
        (json!("x"), "invalid type"),
        (Value::Null, "invalid type"),
    ] {
        let (status, answer) = wiki.call("search", input.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{input}");
        let error = answer["error"].as_str().unwrap();
        assert!(error.contains(why), "{input}: {error}");
    }
    let (status, answer) = wiki.call("write", json!({})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(answer["error"], "there's no tool called write");
}
