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
                let model = |id| json!({ "id": id, "name": id, "efforts": ["low", "high"] });
                let models: Vec<Value> = ids.iter().map(model).collect();
                Json(json!({ "name": "P", "models": models }))
            })
        };
        let system = Router::new()
            .route(
                "/api/packages",
                get(|| async {
                    let package = |name: &str, kind: &str, at: &str| {
                        json!({ "name": name, "kind": kind, "installed_at": at })
                    };
                    Json(json!([
                        package("dev_first", "tunnel", "2026-01-01T00:00:00Z"),
                        package("newer", "package", "2026-02-02T00:00:00Z"),
                        package("mute", "package", "2026-01-01T00:00:00Z"),
                        package("older", "package", "2026-01-02T00:00:00Z"),
                    ]))
                }),
            )
            .route("/pkg/dev_first/ai/v1/models", models(&["claude-sonnet-5-5"]))
            .route("/pkg/newer/ai/v1/models", models(&["claude-sonnet-5-5"]))
            .route("/pkg/older/ai/v1/models", models(&["other", "claude-sonnet-5-5", "claude-opus-5-6"]))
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

    /// The agent makes a UI for `user`; returns its reference.
    async fn make(&self, user: i64, description: &str, input: Value) -> String {
        self.make_from(user, json!({ "description": description, "input": input })).await
    }

    async fn make_from(&self, user: i64, params: Value) -> String {
        let body = json!({ "params": params, "session": "1", "user": user });
        let (status, made) = self.send("POST", "/ai/v1/ui/show/prepare", AGENT, body).await;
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
}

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
    for (method, path) in [("GET", ""), ("POST", "/broken"), ("POST", "/retry"), ("POST", "/fix"), ("POST", "/back")] {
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
async fn lists_its_ui_and_its_skill() {
    let test = Test::new().await;
    let (_, uis) = test.send("GET", "/ai/v1/ui", AGENT, Value::Null).await;
    assert_eq!((&uis[0]["name"], &uis[0]["path"]), (&json!("show"), &json!("/show")));
    let (_, skills) = test.send("GET", "/ai/v1/skills", AGENT, Value::Null).await;
    assert_eq!(skills[0]["name"], "making-uis");
    let request = Request::get("/ai/v1/skills/making-uis/SKILL.md").body(Body::empty()).unwrap();
    let response = test.app.clone().oneshot(request).await.unwrap();
    let text = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let text = String::from_utf8(text.to_vec()).unwrap();
    assert!(text.starts_with("---\nname: making-uis\ndescription: \"Show the user"), "{text}");
    assert!(text.contains("\"ui\": \"ui-maker/show\"") && !text.contains("{{"), "{text}");
}
