//! The API with a fake system, whose model provider does what each request's description says.

use std::{convert::Infallible, sync::Arc, time::Duration};

use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::State,
    http::{Request, StatusCode, header::CONTENT_TYPE},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use brxsys_provider_api::{Effort, Event, MessagesRequest, StopReason, Usage, sse::encode};
use futures_util::{StreamExt, stream};
use serde_json::{Value, json};
use tokio::sync::Mutex;
use tower::ServiceExt;

use crate::{app, db, maker::Maker, models::Models};

/// What the provider was asked, and whether it fails.
#[derive(Clone, Default)]
struct Provider {
    asked: Arc<Mutex<Vec<MessagesRequest>>>,
    failing: Arc<Mutex<Option<&'static str>>>,
    /// The packages that aren't installed any more.
    gone: Arc<Mutex<Vec<&'static str>>>,
}

async fn packages(State(provider): State<Provider>) -> Json<Vec<Value>> {
    let gone = provider.gone.lock().await;
    let all = [
        ("dev_first", "tunnel", "2026-01-01T00:00:00Z"),
        ("newer", "package", "2026-02-02T00:00:00Z"),
        ("mute", "package", "2026-01-01T00:00:00Z"),
        ("older", "package", "2026-01-02T00:00:00Z"),
        ("local", "package", "2026-03-03T00:00:00Z"),
    ];
    let there = all.iter().filter(|(name, ..)| !gone.contains(name));
    let package = |(name, kind, at): &(&str, &str, &str)| {
        json!({ "name": name, "kind": kind, "installed_at": at })
    };
    Json(there.map(package).collect())
}

async fn messages(State(provider): State<Provider>, Json(request): Json<MessagesRequest>) -> Response {
    let mut asked = provider.asked.lock().await;
    let text = Event::Text { text: format!("```html\n<p>design {}</p>\n```", asked.len() + 1) };
    asked.push(request);
    drop(asked);
    let end = Event::Stop { reason: StopReason::EndTurn };
    let usage = Event::Usage(Usage { input: 5, output: 7, ..Usage::default() });
    let events = match *provider.failing.lock().await {
        Some("refuses") => {
            let error = Json(json!({ "error": "not signed in" }));
            return (StatusCode::UNAUTHORIZED, error).into_response();
        }
        Some("fails") => vec![text, Event::error("overloaded", true)],
        Some("breaks off") => vec![text],
        Some("says no UI") => vec![Event::Text { text: "Sorry".into() }, end],
        Some("runs out") => vec![text, Event::Stop { reason: StopReason::MaxTokens }],
        Some("never ends") => {
            let big = encode(&Event::Text { text: "x".repeat(50_000) });
            let events = stream::iter([big.clone(), big]).map(Ok::<_, Infallible>);
            return Body::from_stream(events.chain(stream::pending())).into_response();
        }
        Some("hangs") => {
            let first = stream::iter([Ok::<_, Infallible>(encode(&text))]);
            return Body::from_stream(first.chain(stream::pending())).into_response();
        }
        _ => vec![text, usage, end],
    };
    events.iter().map(encode).collect::<String>().into_response()
}

struct Test {
    app: Router,
    provider: Provider,
    url: String,
    dir: tempfile::TempDir,
}

impl Test {
    async fn new() -> Self {
        let provider = Provider::default();
        let models = |ids: &'static [&'static str]| {
            get(move || async move {
                let model = |id: &&str| {
                    let name = id.to_uppercase();
                    let small = *id == "little";
                    json!({ "id": id, "name": name, "small": small, "efforts": ["low", "high", "new"] })
                };
                let models: Vec<Value> = ids.iter().map(model).collect();
                Json(json!({ "name": "P", "models": models }))
            })
        };
        let system = Router::new()
            .route("/api/packages", get(packages))
            .route("/pkg/dev_first/ai/v1/models", models(&["claude-sonnet-5-5"]))
            .route("/pkg/newer/ai/v1/models", models(&["claude-sonnet-5-5"]))
            .route("/pkg/older/ai/v1/models", models(&["other", "claude-sonnet-5-5", "claude-opus-5-6"]))
            .route("/pkg/local/ai/v1/models", models(&["little", "big"]))
            .route("/pkg/older/ai/v1/messages", post(messages))
            .with_state(provider.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, system).await.unwrap() });
        let dir = tempfile::tempdir().unwrap();
        let app = start(&url, &dir).await;
        Self { app, provider, url, dir }
    }

    async fn restart(&mut self) {
        self.app = start(&self.url, &self.dir).await;
    }

    async fn fail(&self, how: Option<&'static str>) {
        *self.provider.failing.lock().await = how;
    }

    async fn asked(&self) -> usize {
        self.provider.asked.lock().await.len()
    }

    async fn send(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Value,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder().method(method).uri(path);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let request = request.header(CONTENT_TYPE, "application/json");
        let request = request.body(Body::from(body.to_string())).unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    async fn set(&self, method: &str, level: &str, choice: Value) -> (StatusCode, Value) {
        self.send(method, &format!("/api/settings/{level}"), USER, choice).await
    }

    /// A level as the settings page gets it: 0 is the fast one, 1 the capable one.
    async fn level(&self, level: usize) -> Value {
        let (status, settings) = self.send("GET", "/api/settings", USER, Value::Null).await;
        assert_eq!(status, StatusCode::OK);
        settings["levels"][level].clone()
    }

    /// The agent makes a UI for `user`; returns its reference.
    async fn make(&self, user: i64, description: &str, input: Value) -> String {
        self.make_from(user, json!({ "description": description, "input": input })).await
    }

    async fn make_from(&self, user: i64, params: Value) -> String {
        let kind = if params["output"].is_null() { "show" } else { "ask" };
        let body = json!({ "params": params, "session": "1", "user": user });
        let (status, made) = self.send("POST", &format!("/ai/v1/ui/{kind}/prepare"), AGENT, body).await;
        assert_eq!(status, StatusCode::OK, "{made}");
        made["reference"].as_str().unwrap().to_owned()
    }

    async fn as_user(&self, user: &str, method: &str, path: &str, body: Value) -> (StatusCode, Value) {
        let headers = [("x-brxsys-user", user), ("x-brxsys-source-pkg", "ui-maker")];
        self.send(method, &format!("/api/uis/{path}"), &headers, body).await
    }

    /// User 1's UI once it isn't being made any more.
    async fn made(&self, reference: &str) -> Value {
        for _ in 0..500 {
            let (status, ui) = self.as_user("1", "GET", reference, Value::Null).await;
            assert_eq!(status, StatusCode::OK);
            if ui["state"] != "making" && ui["fixing"].is_null() {
                return ui;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("it's never made");
    }

    async fn report(&self, reference: &str, design: &Value, error: &str) {
        let body = json!({ "design": design, "error": error });
        let path = format!("{reference}/broken");
        assert_eq!(self.as_user("1", "POST", &path, body).await.0, StatusCode::ACCEPTED);
    }

    /// User 1 says that something is wrong with a UI; returns it once that's dealt with.
    async fn fixed(&self, reference: &str, wrong: &str, errors: &[&str]) -> Value {
        let design = &self.made(reference).await["design"];
        let body = json!({ "design": design, "wrong": wrong, "errors": errors });
        let path = format!("{reference}/fix");
        assert_eq!(self.as_user("1", "POST", &path, body).await.0, StatusCode::ACCEPTED);
        self.made(reference).await
    }

    async fn go_back(&self, reference: &str, design: &Value) -> Value {
        let path = format!("{reference}/back");
        let (status, _) = self.as_user("1", "POST", &path, json!({ "design": design })).await;
        assert_eq!(status, StatusCode::ACCEPTED);
        self.made(reference).await
    }

    async fn answer(&self, reference: &str, design: &Value) {
        let path = format!("{reference}/answered");
        let (status, _) = self.as_user("1", "POST", &path, json!({ "design": design })).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
}

const USER: &[(&str, &str)] = &[("x-brxsys-user", "1")];
const AGENT: &[(&str, &str)] = &[("x-brxsys-source-pkg", "agent")];

async fn start(url: &str, dir: &tempfile::TempDir) -> Router {
    let db = db::open(&dir.path().join("test.db")).await.unwrap();
    let models = Models::new(Some((url.into(), "token".into())));
    app(Maker::start(db, models).await.unwrap(), None)
}

#[tokio::test]
async fn makes_a_ui_and_uses_it_again() {
    let mut test = Test::new().await;
    let first = test.make(1, "A chart", json!({ "days": [1, 2] })).await;
    let ui = test.made(&first).await;
    assert_eq!((&ui["state"], &ui["html"]), (&json!("ready"), &json!("<p>design 1</p>")));
    {
        let asked = test.provider.asked.lock().await;
        assert_eq!(asked[0].model, "claude-sonnet-5-5");
        assert_eq!(serde_json::to_value(asked[0].effort).unwrap(), "low");
        assert!(asked[0].system.as_ref().unwrap().starts_with("You write one small UI"));
        assert!(asked[0].messages[0].text().contains("What it's for:\nA chart"));
    }

    // Other data of the same shape needs no model, also after a restart.
    test.restart().await;
    let again = test.make(1, "A chart", json!({ "days": [3] })).await;
    assert_ne!(first, again);
    assert_eq!(test.as_user("1", "GET", &again, Value::Null).await.1, ui);
    assert_eq!(test.as_user("1", "GET", &first, Value::Null).await.1, ui);
    assert_eq!(test.asked().await, 1);

    // Another shape, description or user does.
    for (user, description, input) in [
        (1, "A chart", json!({ "days": ["x"] })),
        (1, "A table", json!({ "days": [1] })),
        (2, "A chart", json!({ "days": [1] })),
    ] {
        test.make(user, description, input).await;
    }
    for _ in 0..500 {
        if test.asked().await == 4 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("asked {} times", test.asked().await);
}

#[tokio::test]
async fn a_complex_ui_gets_the_capable_model() {
    let test = Test::new().await;
    let params = |level: &str| json!({ "description": "A chart", "input": { "n": 1 }, "level": level });
    let capable = test.make_from(1, params("capable")).await;
    let ui = test.made(&capable).await;
    let fast = test.make_from(1, params("fast")).await;
    assert_ne!(test.made(&fast).await["design"], ui["design"], "each level has its own");
    let again = test.make_from(1, params("capable")).await;
    assert_eq!(test.made(&again).await, ui);
    test.fixed(&capable, "x", &[]).await;

    let asked = test.provider.asked.lock().await;
    let models: Vec<&str> = asked.iter().map(|request| request.model.as_str()).collect();
    assert_eq!(models, ["claude-opus-5-6", "claude-sonnet-5-5", "claude-opus-5-6"]);
    assert!(asked.iter().all(|request| request.effort == Some(Effort::Low)));
}

#[tokio::test]
async fn equal_ones_at_the_same_time_are_made_once() {
    let test = Test::new().await;
    let one = test.make(1, "A chart", json!({ "n": 1 })).await;
    let two = test.make(1, "A chart", json!({ "n": 2 })).await;
    assert_eq!(test.made(&one).await, test.made(&two).await);
    assert_eq!(test.asked().await, 1);
}

#[tokio::test]
async fn only_its_user_sees_a_ui_and_only_the_agent_makes_one() {
    let test = Test::new().await;
    let reference = test.make(1, "A chart", json!({ "n": 1 })).await;
    let ui = test.made(&reference).await;
    let report = json!({ "design": ui["design"], "error": "x", "wrong": "x", "errors": [] });
    for (method, path) in [("GET", ""), ("POST", "/broken"), ("POST", "/retry"), ("POST", "/fix"), ("POST", "/back"), ("POST", "/answered")] {
        let path = format!("{reference}{path}");
        let (status, _) = test.as_user("2", method, &path, report.clone()).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        let path = format!("/api/uis/{path}");
        let (status, _) = test.send(method, &path, &[], report.clone()).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let for_user = [("x-brxsys-user", "1"), ("x-brxsys-for-user", "1"), AGENT[0]];
        let (status, _) = test.send(method, &path, &for_user, report.clone()).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
    assert_eq!(test.made(&reference).await, ui, "nobody else changed it");

    let params = json!({ "description": "x", "input": {} });
    let body = json!({ "params": params, "session": "1", "user": 1 });
    let page = [("x-brxsys-user", "1"), ("x-brxsys-source-pkg", "ui-maker")];
    for headers in [&page[..], &page[..1], &[]] {
        let (status, _) = test.send("POST", "/ai/v1/ui/show/prepare", headers, body.clone()).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
    let nobody = json!({ "params": params, "session": "1" });
    let (status, _) = test.send("POST", "/ai/v1/ui/show/prepare", AGENT, nobody).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(test.asked().await, 1);
}

#[tokio::test]
async fn checking_makes_nothing() {
    let test = Test::new().await;
    let check = |params: Value| {
        let body = json!({ "params": params, "session": "1", "user": 1 });
        test.send("POST", "/ai/v1/ui/show/check", AGENT, body)
    };
    let (status, _) = check(json!({ "description": "A chart", "input": {} })).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let big = json!({ "description": "A chart", "input": { "x": "x".repeat(16_000) } });
    let (status, body) = check(big).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"].as_str().unwrap().contains("at most 15000"), "{body}");
    let (status, body) = check(json!({ "description": "x", "input": {}, "level": "opus" })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"].as_str().unwrap().contains("\"capable\""), "{body}");
    let output = json!({ "type": "object", "properties": { "password": { "type": "string" } } });
    for step in ["check", "prepare"] {
        let params = json!({ "description": "x", "input": {}, "output": output });
        let body = json!({ "params": params, "session": "1", "user": 1 });
        let (status, body) = test.send("POST", &format!("/ai/v1/ui/ask/{step}"), AGENT, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(body["error"].as_str().unwrap().contains("vault/request"), "{body}");
    }
    let body = json!({ "params": { "description": "x", "input": {} }, "session": "1", "user": 1 });
    assert_eq!(test.send("POST", "/ai/v1/ui/other/check", AGENT, body).await.0, StatusCode::NOT_FOUND);
    assert_eq!(test.asked().await, 0);
}

#[tokio::test]
async fn a_failure_says_why_and_can_be_tried_again() {
    let mut test = Test::new().await;
    for (how, said) in [
        ("refuses", "not signed in"),
        ("fails", "overloaded"),
        ("breaks off", "the model provider broke off in the middle"),
        ("says no UI", "the model answered without a UI"),
        ("runs out", "it got too long for the model"),
        ("never ends", "it got too big, over 60 KB: ask for a simpler one"),
    ] {
        test.fail(Some(how)).await;
        let reference = test.make(1, how, json!({})).await;
        assert_eq!(test.made(&reference).await, json!({ "state": "failed", "error": said }));

        test.fail(None).await;
        let retry = format!("{reference}/retry");
        let status = test.as_user("1", "POST", &retry, Value::Null).await.0;
        assert_eq!(status, StatusCode::ACCEPTED);
        let ui = test.made(&reference).await;
        assert_eq!(ui["state"], "ready", "{how}");
        // One that didn't fail isn't made again.
        test.as_user("1", "POST", &retry, Value::Null).await;
        assert_eq!(test.made(&reference).await, ui);
    }

    // It says how far it is, and the package stopping in the middle is a failure too.
    test.fail(Some("hangs")).await;
    let reference = test.make(1, "hangs", json!({})).await;
    let mut view = Value::Null;
    for _ in 0..500 {
        view = test.as_user("1", "GET", &reference, Value::Null).await.1;
        if view["written"] != 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(view["written"].as_u64().unwrap() > 20, "{view}");
    assert_eq!((&view["state"], &view["fixing"]), (&json!("making"), &json!(false)));
    test.restart().await;
    let error = "the package was restarted in the middle";
    assert_eq!(test.made(&reference).await, json!({ "state": "failed", "error": error }));
}

#[tokio::test]
async fn a_broken_ui_is_written_again_twice() {
    let test = Test::new().await;
    let works = test.make(1, "A chart", json!({ "n": 1 })).await;
    let good = test.made(&works).await;
    let breaks = test.make(1, "A chart", json!({ "n": -1 })).await;
    assert_eq!(test.made(&breaks).await, good);

    // Two tabs report the same: it counts once.
    test.report(&breaks, &good["design"], "n is negative").await;
    test.report(&breaks, &good["design"], "n is negative").await;
    let fixed = test.made(&breaks).await;
    assert_eq!(fixed["html"], "<p>design 2</p>");
    {
        let asked = test.provider.asked.lock().await;
        let messages = &asked[1].messages;
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[1].text(), "<p>design 1</p>");
        assert!(messages[2].text().starts_with("It failed when it ran: n is negative\n"));
    }
    assert_eq!(test.made(&works).await, good, "the one that works keeps its code");
    let next = test.make(1, "A chart", json!({ "n": 5 })).await;
    assert_eq!(test.made(&next).await, fixed, "the broken one isn't used again");

    test.report(&breaks, &fixed["design"], "still").await;
    let last = test.made(&breaks).await;
    assert_eq!(last["html"], "<p>design 3</p>");
    test.report(&breaks, &last["design"], "no luck").await;
    let failed = test.made(&breaks).await;
    assert_eq!(failed["error"], "it still doesn't work after 2 corrections: no luck");
    assert_eq!(test.asked().await, 3);

    test.as_user("1", "POST", &format!("{breaks}/retry"), Value::Null).await;
    assert_eq!(test.made(&breaks).await["html"], "<p>design 4</p>");
    assert_eq!(test.provider.asked.lock().await[3].messages.len(), 1, "from the beginning");
}

#[tokio::test]
async fn the_user_has_a_ui_fixed_everywhere_and_goes_back() {
    let mut test = Test::new().await;
    let here = test.make(1, "A chart", json!({ "n": 1 })).await;
    let first = test.made(&here).await;
    let there = test.make(1, "A chart", json!({ "n": 2 })).await;
    let other = test.make(1, "Another", json!({ "n": 1 })).await;
    let untouched = test.made(&other).await;

    let fixed = test.fixed(&here, " It's in Spanish ", &["x is undefined", "y"]).await;
    assert_eq!(fixed["html"], "<p>design 3</p>");
    assert_eq!((&first["can_go_back"], &fixed["can_go_back"]), (&json!(false), &json!(true)));
    {
        let asked = test.provider.asked.lock().await;
        assert_eq!(asked[2].messages[1].text(), "<p>design 1</p>");
        let said = asked[2].messages[2].text();
        assert!(said.contains("wrong with it:\nIt's in Spanish\n"), "{said}");
        assert!(said.contains("while it was open:\n- x is undefined\n- y\n"), "{said}");
    }
    assert_eq!(test.made(&there).await, fixed);
    assert_eq!(test.made(&other).await, untouched);
    let new = test.make(1, "A chart", json!({ "n": 3 })).await;
    assert_eq!(test.made(&new).await, fixed);

    let again = test.fixed(&here, "", &[]).await;
    assert_eq!(again["html"], "<p>design 4</p>");
    {
        let asked = test.provider.asked.lock().await;
        let said = asked[3].messages[2].text();
        assert!(said.contains("but not what") && !said.contains("Errors"), "{said}");
    }

    // One step at a time, also after a restart, and twice for the same one counts once.
    test.restart().await;
    assert_eq!(test.go_back(&here, &again["design"]).await, fixed);
    assert_eq!(test.go_back(&here, &again["design"]).await, fixed);
    assert_eq!(test.go_back(&here, &fixed["design"]).await, first);
    assert_eq!(test.go_back(&here, &first["design"]).await, first);
    assert_eq!(test.made(&there).await, first);
    let new = test.make(1, "A chart", json!({ "n": 4 })).await;
    assert_eq!(test.made(&new).await, first, "what the user went back from isn't used again");
    assert_eq!(test.asked().await, 4);
}

#[tokio::test]
async fn a_failed_fix_leaves_the_ui_that_was_there() {
    let mut test = Test::new().await;
    let reference = test.make(1, "A chart", json!({ "n": 1 })).await;
    let ui = test.made(&reference).await;
    let left = |error: &str| {
        let mut ui = ui.clone();
        ui["error"] = error.into();
        ui
    };

    test.fail(Some("fails")).await;
    assert_eq!(test.fixed(&reference, "x", &[]).await, left("overloaded"));

    // The fix is there, but doesn't run, and neither do its corrections.
    test.fail(None).await;
    for _ in 0..2 {
        let fix = test.fixed(&reference, "x", &[]).await;
        test.report(&reference, &fix["design"], "one").await;
        let second = test.made(&reference).await;
        assert_ne!(second["html"], ui["html"], "a correction isn't what the user complained about");
        test.report(&reference, &second["design"], "two").await;
        let third = test.made(&reference).await;
        assert_eq!(third["can_go_back"], true);
        test.report(&reference, &third["design"], "three").await;
        let error = "it still doesn't work after 2 corrections: three";
        assert_eq!(test.made(&reference).await, left(error));
    }

    // The provider fails while the fix is corrected.
    let fix = test.fixed(&reference, "x", &[]).await;
    test.fail(Some("fails")).await;
    test.report(&reference, &fix["design"], "one").await;
    assert_eq!(test.made(&reference).await, left("overloaded"));

    // The package stops while the fix is corrected.
    test.fail(None).await;
    let fix = test.fixed(&reference, "x", &[]).await;
    test.fail(Some("hangs")).await;
    test.report(&reference, &fix["design"], "one").await;
    test.restart().await;
    assert_eq!(test.made(&reference).await, left("the package was restarted in the middle"));

    // It shows the UI while it's fixed, and the package stopping in the middle leaves it too.
    test.fail(Some("hangs")).await;
    let asked = test.asked().await;
    let body = json!({ "design": ui["design"], "wrong": "", "errors": [] });
    for _ in 0..2 {
        test.as_user("1", "POST", &format!("{reference}/fix"), body.clone()).await;
    }
    for _ in 0..500 {
        if test.asked().await > asked {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let (_, view) = test.as_user("1", "GET", &reference, Value::Null).await;
    assert_eq!((&view["html"], view["fixing"].is_number()), (&ui["html"], true), "{view}");
    test.restart().await;
    assert_eq!(test.made(&reference).await, left("the package was restarted in the middle"));
    assert_eq!(test.asked().await, asked + 1, "asked for twice, it's written once");

    let long = json!({ "design": ui["design"], "wrong": "x".repeat(2_001), "errors": [] });
    let (status, _) = test.as_user("1", "POST", &format!("{reference}/fix"), long).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn one_that_never_worked_can_be_fixed_too() {
    let test = Test::new().await;
    let reference = test.make(1, "A chart", json!({ "n": 1 })).await;
    for error in ["one", "two", "three"] {
        let design = &test.made(&reference).await["design"];
        test.report(&reference, design, error).await;
    }
    let failed = test.made(&reference).await;
    assert_eq!((&failed["state"], &failed["design"]), (&json!("failed"), &json!(3)));
    let fixed = test.fixed(&reference, "try a table", &[]).await;
    assert_eq!((&fixed["html"], &fixed["can_go_back"]), (&json!("<p>design 4</p>"), &json!(false)));
}

#[tokio::test]
async fn a_ui_that_breaks_while_it_is_fixed_gets_the_fix() {
    let test = Test::new().await;
    let reference = test.make(1, "A chart", json!({ "n": 1 })).await;
    let ui = test.made(&reference).await;
    let body = json!({ "design": ui["design"], "wrong": "", "errors": [] });
    test.as_user("1", "POST", &format!("{reference}/fix"), body).await;
    test.report(&reference, &ui["design"], "from another tab").await;
    assert_eq!(test.made(&reference).await["html"], "<p>design 2</p>");
    assert_eq!(test.asked().await, 2);
}

#[tokio::test]
async fn one_to_answer_is_made_for_its_answer() {
    let mut test = Test::new().await;
    let ask = |kind: &str| {
        let output = json!({ "type": "object", "properties": { "pick": { "type": kind } } });
        json!({ "description": "A list", "input": { "n": 1 }, "output": output })
    };
    let show = test.make(1, "A list", json!({ "n": 1 })).await;
    let show = test.made(&show).await;
    let first = test.make_from(1, ask("integer")).await;
    let ui = test.made(&first).await;
    let other = test.make_from(1, ask("string")).await;
    let other = test.made(&other).await;
    assert!(ui["design"] != show["design"] && ui["design"] != other["design"]);
    let again = test.make_from(1, ask("integer")).await;
    assert_eq!(test.made(&again).await, ui);
    test.restart().await;
    test.fixed(&first, "x", &[]).await;

    let asked = test.provider.asked.lock().await;
    let asks: Vec<bool> = asked
        .iter()
        .map(|request| {
            let told = request.system.as_ref().unwrap().contains("ui.submit(value)");
            assert_eq!(told, request.messages[0].text().contains("JSON Schema of the answer"));
            told
        })
        .collect();
    assert_eq!(asks, [false, true, true, true], "a fix is told of the answer too");
}

#[tokio::test]
async fn an_answered_ui_stays_as_it_is() {
    let mut test = Test::new().await;
    let answered = test.make(1, "A form", json!({ "n": 1 })).await;
    let first = test.made(&answered).await;
    assert_eq!(first["answered"], false);
    let open = test.make(1, "A form", json!({ "n": 2 })).await;
    let other = test.make(1, "Another", json!({ "n": 2 })).await;
    let other = test.made(&other).await;

    test.answer(&answered, &other["design"]).await;
    assert_eq!(test.made(&answered).await, first, "it never showed that one");
    test.answer(&answered, &first["design"]).await;
    let kept = test.made(&answered).await;
    assert_eq!((&kept["design"], &kept["answered"]), (&first["design"], &json!(true)));

    test.report(&answered, &first["design"], "x").await;
    assert_eq!(test.fixed(&answered, "x", &[]).await, kept);
    assert_eq!(test.asked().await, 2);
    // What's done in another UI with the same design doesn't change it either.
    let fixed = test.fixed(&open, "x", &[]).await;
    assert_ne!(fixed["design"], first["design"]);
    assert_eq!(test.made(&answered).await, kept);

    // Going back in the other one leaves one that was answered with the fix.
    let later = test.make(1, "A form", json!({ "n": 3 })).await;
    test.answer(&later, &fixed["design"]).await;
    let later_kept = test.made(&later).await;
    assert_eq!(test.go_back(&open, &fixed["design"]).await, first);
    assert_eq!(test.go_back(&later, &fixed["design"]).await, later_kept);
    test.restart().await;
    assert_eq!(test.made(&later).await, later_kept);
    test.answer(&later, &first["design"]).await;
    assert_eq!(test.made(&later).await, later_kept, "it's answered once");
}

#[tokio::test]
async fn answering_ends_what_was_being_written() {
    let test = Test::new().await;
    let reference = test.make(1, "A form", json!({ "n": 1 })).await;
    let ui = test.made(&reference).await;
    test.fail(Some("hangs")).await;
    let body = json!({ "design": ui["design"], "wrong": "", "errors": [] });
    test.as_user("1", "POST", &format!("{reference}/fix"), body).await;
    test.answer(&reference, &ui["design"]).await;
    let kept = test.made(&reference).await;
    assert_eq!((&kept["design"], &kept["answered"]), (&ui["design"], &json!(true)));

    // It broke in another tab, and is answered in the one where it works.
    test.fail(None).await;
    let reference = test.make(1, "A list", json!({ "n": 1 })).await;
    let ui = test.made(&reference).await;
    test.report(&reference, &ui["design"], "x").await;
    test.answer(&reference, &ui["design"]).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(test.made(&reference).await["design"], ui["design"]);
}

#[tokio::test]
async fn lists_its_uis_and_its_skill() {
    let test = Test::new().await;
    let (_, uis) = test.send("GET", "/ai/v1/ui", AGENT, Value::Null).await;
    assert_eq!((&uis[0]["name"], &uis[0]["path"]), (&json!("show"), &json!("/show")));
    assert_eq!((&uis[1]["name"], &uis[1]["path"]), (&json!("ask"), &json!("/ask")));
    assert_eq!((&uis[0]["answers"], &uis[1]["answers"]), (&Value::Null, &json!(true)));
    let (_, skills) = test.send("GET", "/ai/v1/skills", AGENT, Value::Null).await;
    assert_eq!(skills[0]["name"], "making-uis");
    let request = Request::get("/ai/v1/skills/making-uis/SKILL.md").body(Body::empty()).unwrap();
    let response = test.app.clone().oneshot(request).await.unwrap();
    let text = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let text = String::from_utf8(text.to_vec()).unwrap();
    assert!(text.starts_with("---\nname: making-uis\ndescription: \"Show the user"), "{text}");
    assert!(text.contains("\"ui\": \"ui-maker/show\"") && !text.contains("{{"), "{text}");
}

#[tokio::test]
async fn a_chosen_model_makes_the_next_ui() {
    let mut test = Test::new().await;
    let first = test.make(1, "A chart", json!({})).await;
    let ui = test.made(&first).await;
    let choice = json!({ "provider": "older", "model": "other", "effort": "high" });
    assert_eq!(test.set("PUT", "fast", choice).await.0, StatusCode::NO_CONTENT);
    test.restart().await;
    let again = test.make(1, "A chart", json!({})).await;
    assert_eq!(test.made(&again).await, ui, "those that are there stay");
    assert_eq!(test.as_user("1", "GET", &first, Value::Null).await.1, ui);
    let next = test.make(1, "A table", json!({})).await;
    test.made(&next).await;
    let without_effort = json!({ "provider": "older", "model": "other", "effort": null });
    test.set("PUT", "fast", without_effort).await;
    let next = test.make(1, "A list", json!({})).await;
    test.made(&next).await;
    assert_eq!(test.set("DELETE", "fast", Value::Null).await.0, StatusCode::NO_CONTENT);
    let next = test.make(1, "A map", json!({})).await;
    test.made(&next).await;

    let asked = test.provider.asked.lock().await;
    let asked: Vec<_> = asked.iter().map(|asked| (asked.model.as_str(), asked.effort)).collect();
    let default = ("claude-sonnet-5-5", Some(Effort::Low));
    assert_eq!(asked, [default, ("other", Some(Effort::High)), ("other", None), default]);
}

#[tokio::test]
async fn a_chosen_model_that_is_gone_is_not_replaced() {
    let test = Test::new().await;
    let choice = json!({ "provider": "older", "model": "other", "effort": "low" });
    test.set("PUT", "fast", choice.clone()).await;
    *test.provider.gone.lock().await = vec!["older"];

    let reference = test.make(1, "A chart", json!({})).await;
    let error = "OTHER, the model chosen for fast UIs, can't be used: there's no model provider older \
                 now. Choose another one in the settings of the UI maker";
    assert_eq!(test.made(&reference).await, json!({ "state": "failed", "error": error }));
    let fast = test.level(0).await;
    assert_eq!(fast["problem"], "there's no model provider older now");
    assert_eq!((&fast["uses"], &fast["chosen"]["name"]), (&Value::Null, &json!("OTHER")));
    assert_eq!(test.level(1).await["uses"]["provider"], "P", "the other level goes on");

    // It can't be chosen again while it's gone, and works again once it's back.
    assert_eq!(test.set("PUT", "fast", choice).await.0, StatusCode::BAD_REQUEST);
    test.provider.gone.lock().await.clear();
    test.as_user("1", "POST", &format!("{reference}/retry"), Value::Null).await;
    assert_eq!(test.made(&reference).await["state"], "ready");
}

#[tokio::test]
async fn asks_only_where_somebody_answers() {
    let test = Test::new().await;
    let output = json!({ "type": "object", "properties": { "a": { "type": "string" } } });
    let params = json!({ "description": "x", "input": {}, "output": output });
    let send = async |kind: &str, step: &str, unattended: bool| {
        let body = json!({ "params": params, "session": "1", "user": 1, "unattended": unattended });
        test.send("POST", &format!("/ai/v1/ui/{kind}/{step}"), AGENT, body).await
    };
    for step in ["check", "prepare"] {
        let (status, refused) = send("ask", step, true).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert!(refused["error"].as_str().unwrap().starts_with("nobody is there to answer"), "{refused}");
        assert!(send("ask", step, false).await.0.is_success());
        assert!(send("show", step, true).await.0.is_success(), "there may be someone who looks later");
    }
}

#[tokio::test]
async fn the_agent_always_knows_the_skill() {
    let test = Test::new().await;
    let (_, skills) = test.send("GET", "/ai/v1/skills", AGENT, Value::Null).await;
    assert_eq!((&skills[0]["name"], &skills[0]["pinned"]), (&json!("making-uis"), &json!(true)));
    // The agent leaves out one with a longer description.
    assert!(skills[0]["description"].as_str().unwrap().chars().count() <= 1024);
}

#[tokio::test]
async fn the_settings_say_what_is_used() {
    let test = Test::new().await;
    let (_, settings) = test.send("GET", "/api/settings", USER, Value::Null).await;
    let providers = settings["providers"].as_array().unwrap();
    let ids: Vec<_> = providers.iter().map(|provider| provider["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["mute", "older", "newer", "local", "dev_first"]);
    assert_eq!(providers[0]["problem"], "the model provider mute doesn't answer now");
    assert_eq!((&providers[4]["dev"], &providers[1]["dev"]), (&json!(true), &json!(false)));
    assert_eq!(providers[1]["models"][0]["efforts"], json!(["low", "high"]), "only known ones");

    let uses = |name: &str, stands_in: bool| {
        json!({ "provider": "P", "name": name, "effort": "low", "stands_in": stands_in })
    };
    assert_eq!(test.level(0).await["uses"], uses("CLAUDE-SONNET-5-5", false));
    assert_eq!(test.level(1).await["uses"], uses("CLAUDE-OPUS-5-6", false));
    *test.provider.gone.lock().await = vec!["older", "newer", "dev_first"];
    assert_eq!(test.level(0).await["uses"], uses("LITTLE", true));
    assert_eq!(test.level(1).await["uses"], uses("BIG", true));
    assert_eq!(test.level(1).await["preferred"], "Claude Opus 5.6");
    test.provider.gone.lock().await.push("local");
    let fast = test.level(0).await;
    assert_eq!(fast["problem"], "there's no model provider that can answer now");
    assert_eq!(fast["uses"], Value::Null);
}

#[tokio::test]
async fn only_a_user_changes_the_settings_to_what_there_is() {
    let test = Test::new().await;
    let choice = json!({ "provider": "older", "model": "other", "effort": "low" });
    let for_user = [USER[0], ("x-brxsys-for-user", "1"), AGENT[0]];
    for (headers, refused) in [(AGENT, StatusCode::UNAUTHORIZED), (&for_user, StatusCode::FORBIDDEN)] {
        for (method, path) in [("GET", ""), ("PUT", "/fast"), ("DELETE", "/fast")] {
            let path = format!("/api/settings{path}");
            assert_eq!(test.send(method, &path, headers, choice.clone()).await.0, refused, "{path}");
        }
    }
    for (choice, said) in [
        (json!({ "provider": "none", "model": "other" }), "there's no model provider none now"),
        (json!({ "provider": "mute", "model": "other" }), "the model provider mute doesn't answer now"),
        (json!({ "provider": "older", "model": "none" }), "P doesn't offer it now"),
        (json!({ "provider": "older", "model": "other", "effort": "max" }), "OTHER doesn't have this effort"),
        (json!({ "provider": "older", "model": "other", "effort": "new" }), "OTHER doesn't have this effort"),
    ] {
        assert_eq!(test.set("PUT", "fast", choice).await, (StatusCode::BAD_REQUEST, json!({ "error": said })));
    }
    assert_eq!(test.set("PUT", "slow", choice).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(test.level(0).await["chosen"], Value::Null);
}

#[tokio::test]
async fn usage_is_of_each_level_in_the_last_30_days() {
    let test = Test::new().await;
    for (description, level) in [("a", "fast"), ("a", "fast"), ("b", "fast"), ("c", "fast"), ("a", "capable")] {
        let params = json!({ "description": description, "input": {}, "level": level });
        test.made(&test.make_from(1, params).await).await;
    }
    let db = db::open(&test.dir.path().join("test.db")).await.unwrap();
    for (design, age) in [(1, "-31 days"), (2, "-29 days")] {
        sqlx::query("UPDATE designs SET created_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?) WHERE id = ?")
            .bind(age)
            .bind(design)
            .execute(&db)
            .await
            .unwrap();
    }
    let usage = |uis: i64| json!({ "uis": uis, "input_tokens": 5 * uis, "output_tokens": 7 * uis });
    assert_eq!(test.level(0).await["usage"], usage(2));
    assert_eq!(test.level(1).await["usage"], usage(1));
}
