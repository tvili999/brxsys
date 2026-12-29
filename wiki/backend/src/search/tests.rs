//! Search from the API down, with a fake system that has one embedding provider.

use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{Path, State},
    http::{Method, Request, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use brxsys_embedding_provider_api::{EmbedRequest, EmbedResponse, Kind};
use serde_json::{Value, json};
use tokio::sync::Semaphore;
use tower::ServiceExt;

use super::{Providers, Search, index};
use crate::{AppState, events::Events};

/// What the fake models know the meaning of: words for the same thing, in any language.
const MEANINGS: [&[&str]; 5] = [
    &["container", "restart", "recreate", "konténer", "újraindítani"],
    &["backup", "snapshot", "mentés", "copy"],
    &["invoice", "bill", "számla"],
    &["garden", "flower"],
    &["label", "tag"],
];

/// A provider with two models, `small` and `large`.
struct Fake {
    models: Mutex<Vec<&'static str>>,
    down: Mutex<bool>,
    /// Every passage embedded, with its model.
    passages: Mutex<Vec<(String, String)>>,
    /// How many more requests for passages `large` answers.
    large: Semaphore,
}

impl Fake {
    fn vector(text: &str) -> Vec<f32> {
        let text = text.to_lowercase();
        let mut vector: Vec<f32> = MEANINGS
            .iter()
            .map(|words| f32::from(u8::from(words.iter().any(|word| text.contains(word)))))
            .collect();
        vector.push(0.1);
        let length = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
        vector.iter().map(|value| value / length).collect()
    }

    fn take_passages(&self) -> Vec<String> {
        let taken = std::mem::take(&mut *self.passages.lock().unwrap());
        taken.into_iter().map(|(_, text)| text).collect()
    }
}

fn refused(status: StatusCode, error: &str) -> Response {
    (status, Json(json!({ "error": error }))).into_response()
}

async fn fake_models(State(fake): State<Arc<Fake>>) -> Response {
    if *fake.down.lock().unwrap() {
        return StatusCode::BAD_GATEWAY.into_response();
    }
    let models: Vec<Value> = fake
        .models
        .lock()
        .unwrap()
        .iter()
        .map(|id| json!({ "id": id, "name": format!("The {id} one"), "dimensions": 6, "max_tokens": 256 }))
        .collect();
    Json(json!({ "name": "Fake", "models": models })).into_response()
}

async fn fake_embed(
    State(fake): State<Arc<Fake>>,
    Path(_): Path<String>,
    Json(request): Json<EmbedRequest>,
) -> Response {
    if request.kind == Kind::Passage && request.model == "large" {
        fake.large.acquire().await.unwrap().forget();
    }
    if *fake.down.lock().unwrap() {
        return StatusCode::BAD_GATEWAY.into_response();
    }
    if !fake.models.lock().unwrap().contains(&request.model.as_str()) {
        return refused(StatusCode::CONFLICT, "it isn't downloaded");
    }
    if request.kind == Kind::Passage {
        let texts = request.texts.iter().map(|text| (request.model.clone(), text.clone()));
        fake.passages.lock().unwrap().extend(texts);
    }
    Json(EmbedResponse {
        vectors: request.texts.iter().map(|text| Fake::vector(text)).collect(),
        model: request.model,
    })
    .into_response()
}

struct Wiki {
    app: Router,
    state: AppState,
    fake: Arc<Fake>,
    dir: tempfile::TempDir,
}

impl Wiki {
    async fn new() -> Self {
        let fake = Arc::new(Fake {
            models: Mutex::new(vec!["small", "large"]),
            down: Mutex::new(false),
            passages: Mutex::default(),
            large: Semaphore::new(0),
        });
        let system = Router::new()
            .route("/api/packages", get(async || Json(json!([{ "name": "fake" }]))))
            .route("/pkg/{package}/embeddings/v1/models", get(fake_models))
            .route("/pkg/{package}/embeddings/v1/embed", post(fake_embed))
            .with_state(Arc::clone(&fake));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async { axum::serve(listener, system).await });

        let dir = tempfile::tempdir().unwrap();
        let state = AppState {
            db: crate::db::open(&dir.path().join("wiki.db")).await.unwrap(),
            events: Events::new(),
            data_dir: dir.path().to_path_buf().into(),
            search: Search::new(Providers::new(Some((url, "token".into())))),
        };
        Self {
            app: crate::api::router(state.clone()),
            state,
            fake,
            dir,
        }
    }

    async fn started() -> Self {
        let wiki = Self::new().await;
        index::start(&wiki.state);
        wiki
    }

    async fn call(&self, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header("x-brxsys-user", "1")
            .header("x-brxsys-username", "alice")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    async fn ok(&self, method: Method, path: &str, body: Value) -> Value {
        let (status, value) = self.call(method, path, body).await;
        assert!(status.is_success(), "{path}: {status} {value}");
        value
    }

    async fn page(&self, title: &str, content: &str, parent: Option<i64>) -> i64 {
        let page = json!({ "title": title, "content": content, "parent_id": parent });
        self.ok(Method::POST, "/pages", page).await["id"].as_i64().unwrap()
    }

    async fn edit(&self, id: i64, mut change: Value) {
        let page = self.ok(Method::GET, &format!("/pages/{id}"), Value::Null).await;
        change["version"] = page["version"].clone();
        self.ok(Method::PATCH, &format!("/pages/{id}"), change).await;
    }

    async fn choose(&self, model: Value) {
        self.ok(Method::PUT, "/search/settings", json!({ "model": model })).await;
    }

    async fn use_model(&self, id: &str) {
        self.choose(json!({ "provider": "fake", "id": id })).await;
        self.indexed().await;
    }

    async fn settings(&self) -> Value {
        self.ok(Method::GET, "/search/settings", Value::Null).await
    }

    async fn search_for(&self, query: &str) -> Value {
        let query: String = query
            .bytes()
            .map(|byte| format!("%{byte:02X}"))
            .collect();
        self.ok(Method::GET, &format!("/search?q={query}"), Value::Null).await
    }

    /// The results as `title # heading`.
    async fn found(&self, query: &str) -> Vec<String> {
        self.search_for(query).await["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(|hit| {
                let title = hit["title"].as_str().unwrap();
                match hit["heading"].as_str() {
                    Some(heading) => format!("{title} # {heading}"),
                    None => title.to_owned(),
                }
            })
            .collect()
    }

    /// Waits until every page is in the index, and all of it is embedded.
    async fn indexed(&self) {
        self.until("everything is indexed", async || {
            // In one transaction: what's split between two reads isn't embedded yet.
            let mut tx = self.state.db.begin().await.unwrap();
            let pages = index::Pages::load(&mut tx).await.unwrap();
            let indexes = index::indexes(&mut tx).await.unwrap();
            let (done, total) = index::progress(&mut tx, indexes[0].id).await.unwrap();
            indexes.len() == 1
                && index::outdated(&mut tx, indexes[0].id, &pages).await.unwrap().is_empty()
                && (indexes[0].model().is_none() || done == total)
        })
        .await;
    }

    async fn until(&self, what: &str, mut done: impl AsyncFnMut() -> bool) {
        for _ in 0..1000 {
            if done().await {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("waited too long until {what}");
    }
}

#[tokio::test]
async fn words_are_found_without_a_model() {
    let wiki = Wiki::started().await;
    let top = wiki.page("Packages", "", None).await;
    let page = wiki
        .page(
            "Dev tunnels",
            "Intro.\n\n## Starting\n\nPut it in `.env` as `BRXSYS_API_TOKEN`.\n\n## Árvíz\n\nRun `docker compose up -d --force-recreate`.",
            Some(top),
        )
        .await;
    wiki.page("Other", "A token of docker appreciation, up to you", None).await;
    wiki.indexed().await;

    let found = wiki.search_for("BRXSYS_API_TOKEN").await;
    assert_eq!(found["by_meaning"], false);
    assert_eq!(found["problem"], Value::Null);
    assert_eq!(
        found["results"],
        json!([{
            "page_id": page,
            "title": "Dev tunnels",
            "heading": "Starting",
            "path": [{ "id": top, "title": "Packages" }],
            "snippet": "Put it in .env as BRXSYS_API_TOKEN.",
            "link": format!("#/page/{page}?at=starting"),
        }])
    );
    assert_eq!(wiki.found("docker compose up -d --force-recreate").await[0], "Dev tunnels # Árvíz");
    // Accents and case don't matter, and the last word can be unfinished.
    assert_eq!(wiki.found("ARVIZ").await, ["Dev tunnels # Árvíz"]);
    assert_eq!(wiki.found("appreci").await, ["Other"]);
    // The title, first as the page itself, and the place in the tree.
    assert_eq!(wiki.found("dev tunnels").await[0], "Dev tunnels");
    assert_eq!(wiki.found("packages").await.len(), 4);
    for nothing in ["zebra", "", "  ", "?!\"*", "\"", "NOT", "a:b OR ("] {
        let found = wiki.found(nothing).await;
        assert!(found.iter().all(|hit| hit == "Other"), "{nothing}: {found:?}");
    }
    assert!(wiki.found("zebra").await.is_empty());
}

#[tokio::test]
async fn results_have_a_few_of_each_page_and_a_limit() {
    let wiki = Wiki::started().await;
    let sections: String = (0..8).map(|n| format!("## Part {n}\n\nzebra\n\n")).collect();
    let long = format!("# Long\n\n{}", "zebra and more words\n\n".repeat(300));
    wiki.page("Many", &sections, None).await;
    wiki.page("Long", &long, None).await;
    wiki.indexed().await;
    let found = wiki.found("zebra").await;
    assert_eq!(found.iter().filter(|hit| hit.starts_with("Many")).count(), 3);
    // The parts of a section are one result.
    assert_eq!(found.iter().filter(|hit| hit.starts_with("Long")).count(), 1);
    let one = wiki.ok(Method::GET, "/search?q=zebra&limit=1", Value::Null).await;
    assert_eq!(one["results"].as_array().unwrap().len(), 1);
    let (status, _) = wiki.call(Method::GET, "/search?q=zebra&limit=x", Value::Null).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn questions_are_found_by_meaning() {
    let wiki = Wiki::started().await;
    wiki.page("Tunnels", "## When labels change\n\nRecreate the container.", None).await;
    wiki.page("Money", "The invoice is sent every month.", None).await;
    wiki.page("Plants", "Flower beds, and how to water them in the summer.", None).await;
    wiki.use_model("small").await;

    let found = wiki.search_for("Hogyan kell újraindítani?").await;
    assert_eq!(found["by_meaning"], true);
    assert_eq!(found["results"][0]["heading"], "When labels change");
    assert_eq!(wiki.found("how is the bill paid").await[0], "Money");
    // A page's name goes to the page, whatever is closer to it.
    assert_eq!(wiki.found("tunn").await[0], "Tunnels");
    // What's embedded says where the passage is.
    let passages = wiki.fake.take_passages();
    assert!(passages.contains(&"Tunnels\nWhen labels change\nRecreate the container.".to_owned()));
}

#[tokio::test]
async fn only_what_changed_is_embedded_again() {
    let wiki = Wiki::started().await;
    let parent = wiki.page("Parent", "", None).await;
    let page = wiki
        .page("Page", "Start.\n\n## One\n\nThe backup.\n\n## Two\n\nThe garden.", Some(parent))
        .await;
    wiki.use_model("small").await;
    // The parent has no text to embed.
    assert_eq!(wiki.fake.take_passages().len(), 3);

    let change = json!({ "replacements": [{ "old_text": "The backup.", "new_text": "The invoice." }] });
    wiki.edit(page, change).await;
    wiki.until("the new text is found, and the old one isn't", async || {
        wiki.found("invoice").await.first().is_some_and(|hit| hit == "Page # One")
            && !wiki.search_for("backup").await.to_string().contains("The backup")
    })
    .await;
    wiki.indexed().await;
    assert_eq!(wiki.fake.take_passages(), ["Parent / Page\nOne\nThe invoice."]);

    // Another order, and a heading with the same name before it: the text is as it was.
    let content = "Start.\n\n## Two\n\nThe garden.\n\n## One\n\nThe invoice.";
    wiki.edit(page, json!({ "content": content })).await;
    wiki.indexed().await;
    assert!(wiki.fake.take_passages().is_empty());

    // A new name of a page above is part of each passage.
    wiki.edit(parent, json!({ "title": "Renamed" })).await;
    wiki.indexed().await;
    let passages = wiki.fake.take_passages();
    assert_eq!(passages.len(), 3);
    assert!(passages.iter().all(|text| text.starts_with("Renamed")));
    assert_eq!(wiki.found("renamed").await.len(), 4);

    // Deleted with the page it's under, and back.
    wiki.ok(Method::DELETE, &format!("/pages/{parent}"), Value::Null).await;
    assert!(wiki.found("invoice").await.is_empty());
    wiki.indexed().await;
    let left: i64 = sqlx::query_scalar("SELECT (SELECT COUNT(*) FROM passages) + (SELECT COUNT(*) FROM vectors)")
        .fetch_one(&wiki.state.db)
        .await
        .unwrap();
    assert_eq!(left, 0);
    wiki.ok(Method::POST, &format!("/pages/{parent}/restore"), Value::Null).await;
    wiki.indexed().await;
    assert_eq!(wiki.found("invoice").await[0], "Page # One");
}

#[tokio::test]
async fn a_new_model_takes_over_once_its_index_is_complete() {
    let wiki = Wiki::started().await;
    for n in 0..40 {
        wiki.page(&format!("Page {n}"), "The backup.", None).await;
    }
    wiki.use_model("small").await;
    wiki.choose(json!({ "provider": "fake", "id": "large" })).await;
    let meanwhile = async || {
        let found = wiki.search_for("mentés").await;
        assert_eq!(found["by_meaning"], true);
        assert_eq!(found["results"].as_array().unwrap().len(), 10);
    };
    wiki.fake.large.add_permits(1);
    wiki.until("a part is done", async || {
        meanwhile().await;
        wiki.settings().await["done"] == 16
    })
    .await;
    let settings = wiki.settings().await;
    assert_eq!(settings["total"], 40);
    assert_eq!(settings["replacing"], true);
    assert_eq!(settings["model"], json!({ "provider": "fake", "id": "large", "name": "The large one" }));
    assert_eq!(settings["until_then"]["id"], "small");

    // A page made meanwhile gets into both.
    wiki.page("New", "The invoice.", None).await;
    wiki.until("it's in the old index", async || wiki.found("számla").await.first().is_some_and(|hit| hit == "New"))
        .await;

    wiki.fake.large.add_permits(100);
    wiki.until("the new one is used", async || {
        meanwhile().await;
        wiki.settings().await["replacing"] == false
    })
    .await;
    let settings = wiki.settings().await;
    assert_eq!((&settings["done"], &settings["total"]), (&json!(41), &json!(41)));
    assert_eq!(wiki.found("számla").await[0], "New");
    let old: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM passages WHERE index_id != (SELECT id FROM search_indexes)")
        .fetch_one(&wiki.state.db)
        .await
        .unwrap();
    assert_eq!(old, 0);

    // Without a model again.
    wiki.choose(Value::Null).await;
    wiki.indexed().await;
    assert_eq!(wiki.settings().await["model"], Value::Null);
    assert_eq!(wiki.found("backup").await.len(), 10);
}

#[tokio::test]
async fn going_back_to_the_old_model_keeps_its_index() {
    let wiki = Wiki::started().await;
    wiki.page("Page", "The backup.", None).await;
    wiki.use_model("small").await;
    wiki.fake.take_passages();
    wiki.choose(json!({ "provider": "fake", "id": "large" })).await;
    assert_eq!(wiki.settings().await["replacing"], true);
    wiki.choose(json!({ "provider": "fake", "id": "small" })).await;
    assert_eq!(wiki.settings().await["replacing"], false);
    wiki.indexed().await;
    assert!(wiki.fake.take_passages().is_empty());
}

#[tokio::test]
async fn a_provider_thats_down_leaves_the_words_and_is_caught_up_with() {
    let wiki = Wiki::started().await;
    wiki.page("First", "The backup.", None).await;
    wiki.use_model("small").await;

    *wiki.fake.down.lock().unwrap() = true;
    let page = wiki.page("Second", "The invoice.", None).await;
    wiki.until("it's found by words", async || wiki.found("invoice").await == ["Second"]).await;
    let found = wiki.search_for("backup").await;
    assert_eq!(found["by_meaning"], false);
    assert!(found["problem"].as_str().unwrap().contains("fake isn't answering"));
    assert_eq!(found["results"][0]["title"], "First");
    let settings = wiki.settings().await;
    assert!(settings["problem"].as_str().unwrap().contains("fake isn't answering"));
    assert_eq!(settings["model"]["name"], "The small one");

    *wiki.fake.down.lock().unwrap() = false;
    wiki.indexed().await;
    // The pause after a failed query is over later.
    *wiki.state.search.failed.lock().unwrap() = None;
    assert_eq!(wiki.found("számla").await[0], "Second");
    assert_eq!(wiki.settings().await["problem"], Value::Null);

    // Its model is removed, and another one chosen.
    *wiki.fake.models.lock().unwrap() = vec!["large"];
    wiki.edit(page, json!({ "content": "The garden." })).await;
    wiki.until("the page says so", async || {
        let problem = wiki.settings().await["problem"].to_string();
        problem.contains("doesn't have The small one any more")
    })
    .await;
    wiki.fake.large.add_permits(100);
    wiki.use_model("large").await;
    *wiki.state.search.failed.lock().unwrap() = None;
    assert_eq!(wiki.found("flower").await[0], "Second");
}

#[tokio::test]
async fn indexing_goes_on_after_a_restart() {
    let wiki = Wiki::new().await;
    wiki.page("Page", "The backup.", None).await;
    // Chosen, and stopped before anything was done.
    wiki.choose(json!({ "provider": "fake", "id": "small" })).await;
    index::sync(&wiki.state).await.unwrap();
    assert!(wiki.fake.take_passages().is_empty());

    let state = AppState {
        db: crate::db::open(&wiki.dir.path().join("wiki.db")).await.unwrap(),
        ..wiki.state.clone()
    };
    index::start(&state);
    wiki.indexed().await;
    assert_eq!(wiki.found("mentés").await, ["Page"]);
}

#[tokio::test]
async fn only_models_that_are_there_can_be_chosen() {
    let wiki = Wiki::started().await;
    for (model, status) in [
        (json!({ "provider": "fake", "id": "huge" }), StatusCode::BAD_REQUEST),
        (json!({ "provider": "other", "id": "small" }), StatusCode::BAD_REQUEST),
        (json!("small"), StatusCode::BAD_REQUEST),
    ] {
        let (answer, body) = wiki
            .call(Method::PUT, "/search/settings", json!({ "model": model }))
            .await;
        assert_eq!(answer, status, "{model}");
        assert!(body["error"].is_string());
    }
    let settings = wiki.settings().await;
    let ids: HashSet<&str> = settings["providers"][0]["models"]
        .as_array()
        .unwrap()
        .iter()
        .map(|model| model["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, HashSet::from(["small", "large"]));
    assert_eq!(settings["model"], Value::Null);
}

#[tokio::test]
async fn only_an_explicit_null_turns_the_model_off() {
    let wiki = Wiki::started().await;
    wiki.use_model("small").await;
    for body in [json!({}), json!({ "modell": null }), Value::Null] {
        let (status, answer) = wiki
            .call(Method::PUT, "/search/settings", body.clone())
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert!(answer["error"].is_string(), "{body}: {answer}");
        assert_eq!(wiki.settings().await["model"]["id"], "small", "{body}");
    }
    wiki.choose(Value::Null).await;
    assert_eq!(wiki.settings().await["model"], Value::Null);
}
