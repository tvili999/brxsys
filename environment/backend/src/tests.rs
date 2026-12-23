//! The core end to end: its tools and API against test providers (see
//! `examples/test-provider`), served in-process behind a fake system that lists them by label and
//! proxies `/pkg/<provider>/` to them, as the real one does.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Json, Router,
    body::Body,
    extract::{Path, Request, State},
    http::{HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::{any, get},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use brxsys_environment_provider_api::MAX_FILE_BYTES;
use brxsys_tool_api::{Content, ToolCall, ToolOutput};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::{AppState, app, registry::Registry, system_api::SystemApi};

#[allow(dead_code)]
#[path = "../examples/test-provider/provider.rs"]
mod test_provider;

use test_provider::TestProvider;

/// The fake system's packages: a provider's router, or none when it's down.
type Packages = Arc<Mutex<BTreeMap<String, Option<Router>>>>;

async fn proxy(
    State(packages): State<Packages>,
    Path((package, rest)): Path<(String, String)>,
    mut request: Request,
) -> Response {
    let router = packages.lock().unwrap().get(&package).cloned().flatten();
    let Some(router) = router else {
        return (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "error": format!("{package} isn't running") })),
        )
            .into_response();
    };
    *request.uri_mut() = format!("/{rest}").parse().unwrap();
    // The system says which package calls; the core calls as `environment`.
    request.headers_mut().insert(
        "x-brxsys-source-pkg",
        HeaderValue::from_static("environment"),
    );
    router.oneshot(request).await.unwrap()
}

/// A fake system with these providers, and the core's app using it.
async fn setup(providers: &[(&str, &TestProvider)]) -> (Router, Arc<Registry>, Packages) {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let packages: Packages = Arc::new(Mutex::new(
        providers
            .iter()
            .map(|(name, provider)| ((*name).to_owned(), Some((*provider).clone().router())))
            .collect(),
    ));
    let listed = Arc::clone(&packages);
    let fake = Router::new()
        .route(
            "/api/packages",
            get(move || async move {
                let names: Vec<Value> = listed
                    .lock()
                    .unwrap()
                    .keys()
                    .map(|name| json!({ "name": name, "kind": "package" }))
                    .collect();
                Json(names)
            }),
        )
        .route("/pkg/{package}/{*rest}", any(proxy))
        .with_state(Arc::clone(&packages));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, fake).await.unwrap() });

    let registry = Arc::new(Registry::new(SystemApi::at(&url, "token")));
    let state = AppState {
        registry: Arc::clone(&registry),
        shell_calls: Arc::default(),
    };
    (app(state, None), registry, packages)
}

async fn request(
    app: &Router,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut request = Request::builder().method(method).uri(path);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let request = match body {
        Some(body) => request
            .header("content-type", "application/json")
            .body(Body::from(body.to_string())),
        None => request.body(Body::empty()),
    };
    let response = app.clone().oneshot(request.unwrap()).await.unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// Calls a tool as the agent, in session `s1`; its whole output.
async fn output(app: &Router, name: &str, input: Value) -> ToolOutput {
    output_in(app, "s1", name, input).await
}

/// Calls a tool as the agent, in the session; its whole output.
async fn output_in(app: &Router, session: &str, name: &str, input: Value) -> ToolOutput {
    let call = ToolCall {
        input,
        session: session.into(),
        user: Some(1),
    };
    let (status, body) = request(
        app,
        "POST",
        &format!("/ai/v1/tools/{name}"),
        &[("x-brxsys-source-pkg", "agent")],
        Some(serde_json::to_value(call).unwrap()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    serde_json::from_value(body).unwrap()
}

/// Cancels a call as the agent does when it stops the run that waited for it, in the session.
async fn cancel(app: &Router, session: &str, name: &str, input: Value) -> StatusCode {
    let call = ToolCall {
        input,
        session: session.into(),
        user: Some(1),
    };
    let (status, body) = request(
        app,
        "POST",
        &format!("/ai/v1/tools/{name}/cancel"),
        &[("x-brxsys-source-pkg", "agent")],
        Some(serde_json::to_value(call).unwrap()),
    )
    .await;
    assert!(status != StatusCode::NO_CONTENT || body.is_null(), "{body}");
    status
}

/// Calls a tool as the agent, in session `s1`; the text, and whether it's an error.
async fn tool(app: &Router, name: &str, input: Value) -> (String, bool) {
    let output = output(app, name, input).await;
    let Content::Text { text } = &output.content[0] else {
        panic!("not text");
    };
    (text.clone(), output.is_error)
}

async fn ok(app: &Router, name: &str, input: Value) -> String {
    let (text, error) = tool(app, name, input).await;
    assert!(!error, "{name} failed: {text}");
    text
}

async fn fails(app: &Router, name: &str, input: Value) -> String {
    let (text, error) = tool(app, name, input).await;
    assert!(error, "{name} didn't fail: {text}");
    text
}

#[tokio::test]
async fn lists_tools_for_packages_and_users() {
    let (app, _, _) = setup(&[]).await;
    let (status, body) = request(
        &app,
        "GET",
        "/ai/v1/tools",
        &[("x-brxsys-source-pkg", "agent")],
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let names: Vec<&str> = body
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "list",
            "shell",
            "shell_wait",
            "shell_send",
            "shell_close",
            "read_file",
            "write_file",
            "edit_file"
        ]
    );
    let (status, _) = request(&app, "GET", "/ai/v1/tools", &[], None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = request(
        &app,
        "POST",
        "/ai/v1/tools/nope",
        &[("x-brxsys-source-pkg", "agent")],
        Some(json!({"input": {}, "session": "s"})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(
        ok(&app, "list", json!({}))
            .await
            .contains("There are no environments")
    );
}

#[tokio::test]
async fn runs_shells_in_the_providers_environments() {
    let incus = TestProvider::new("Incus", &["dev"]);
    let (app, _, _) = setup(&[("environment-incus", &incus)]).await;
    let run = |command: &str| json!({ "environment": "dev", "command": command });

    assert_eq!(ok(&app, "shell", run("echo hi")).await, "hi\n[exit code 0]");
    // The shell keeps its state.
    ok(&app, "shell", run("cd /tmp")).await;
    assert_eq!(ok(&app, "shell", run("pwd")).await, "/tmp\n[exit code 0]");
    // Another shell is another terminal.
    let other = json!({ "environment": "dev", "command": "pwd", "shell": "server" });
    assert_eq!(ok(&app, "shell", other).await, "/root\n[exit code 0]");
    assert_eq!(
        ok(&app, "shell", run("nope")).await,
        "bash: nope: command not found\n[exit code 127]"
    );
    assert!(ok(&app, "shell", run("env")).await.contains("BRX_URL="));

    // A command that keeps running.
    let text = ok(
        &app,
        "shell",
        json!({ "environment": "dev", "command": "read", "timeout": 3 }),
    )
    .await;
    assert_eq!(
        text,
        "[still running after 3 s: environment_shell_wait waits for more, environment_shell_send \
         gives it input or interrupts it]"
    );
    let busy = fails(&app, "shell", run("echo again")).await;
    assert!(busy.contains("still running"), "{busy}");
    let list = ok(&app, "list", json!({})).await;
    assert!(
        list.contains("- dev: running, provider Incus (environment-incus), test"),
        "{list}"
    );
    assert!(list.contains("commands can run"), "{list}");
    assert!(
        list.contains("shells: main (running), server (idle)"),
        "{list}"
    );
    let text = ok(
        &app,
        "shell_send",
        json!({ "environment": "dev", "text": "yes\n" }),
    )
    .await;
    assert_eq!(text, "yes\n[exit code 0]");
    assert_eq!(
        ok(&app, "shell_wait", json!({ "environment": "dev" })).await,
        "[nothing is running in this shell]"
    );
    ok(&app, "shell", run("sleep 100")).await;
    let text = ok(
        &app,
        "shell_send",
        json!({ "environment": "dev", "interrupt": true }),
    )
    .await;
    assert_eq!(text, "^C\n[exit code 130]");
    assert!(
        fails(&app, "shell_send", json!({ "environment": "dev" }))
            .await
            .contains("give text")
    );

    assert_eq!(
        ok(
            &app,
            "shell_close",
            json!({ "environment": "dev", "shell": "server" })
        )
        .await,
        "closed the shell \"server\""
    );
    let closed = fails(
        &app,
        "shell_close",
        json!({ "environment": "dev", "shell": "server" }),
    )
    .await;
    assert!(closed.contains("no shell"), "{closed}");

    // What the model gets wrong.
    let missing = fails(
        &app,
        "shell",
        json!({ "environment": "prod", "command": "ls" }),
    )
    .await;
    assert_eq!(
        missing,
        "there's no environment called \"prod\"; environment_list has them"
    );
    let bad = fails(
        &app,
        "shell",
        json!({ "environment": "dev", "command": "ls", "shell": "a b" }),
    )
    .await;
    assert!(bad.contains("a shell's name"), "{bad}");
    let bad = fails(&app, "shell", json!({ "vm": "dev", "command": "ls" })).await;
    assert!(bad.starts_with("invalid input"), "{bad}");
    let bad = fails(&app, "list", json!({ "vm": "dev" })).await;
    assert!(bad.starts_with("invalid input"), "{bad}");
    ok(&app, "list", Value::Null).await;

    // A stopped environment can't run commands.
    incus.set_running("dev", false);
    let stopped = fails(&app, "shell", run("echo hi")).await;
    assert_eq!(stopped, "dev isn't running (stopped)");
}

#[tokio::test]
async fn a_cancelled_call_interrupts_its_command() {
    let incus = TestProvider::new("Incus", &["dev"]);
    let (app, _, _) = setup(&[("environment-incus", &incus)]).await;
    // Commands run and are waited for as in a real shell.
    incus.set_slow(Some(Duration::ZERO));
    let run = |command: &str, shell: &str, timeout: u64| json!({ "environment": "dev", "command": command, "shell": shell, "timeout": timeout });
    let text_in = |session: &'static str, name: &'static str, input: Value| {
        let app = app.clone();
        async move {
            let output = output_in(&app, session, name, input).await;
            let Content::Text { text } = &output.content[0] else {
                panic!("not text");
            };
            text.clone()
        }
    };
    // A call in session s1 that the test stops while it waits: its text, and whether it failed.
    let waiting = |name: &'static str, input: Value| {
        let app = app.clone();
        tokio::spawn(async move { tool(&app, name, input).await })
    };
    let started = |session: &'static str, shell: &'static str| async move {
        for _ in 0..300 {
            let list = text_in(session, "list", json!({})).await;
            if list.contains(&format!("{shell} (running)")) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("{shell} in {session} didn't start");
    };
    let stopped = (
        "the run was stopped before this call finished".to_owned(),
        true,
    );
    let header = "[the last run was stopped while it waited for this shell; what the shell had \
                  for it:]\n";
    let idle = "[nothing is running in this shell]";
    let wait = json!({ "environment": "dev", "timeout": 1 });

    // A command of several lines: the rest doesn't run. A command in another shell, and one in
    // another session's shell of the same name, go on.
    ok(&app, "shell", run("sleep 100", "server", 1)).await;
    text_in("s2", "shell", run("sleep 100", "main", 1)).await;
    let long = run("echo started\nsleep 100\necho rest", "main", 60);
    let call = waiting("shell", long.clone());
    started("s1", "main").await;
    assert_eq!(
        cancel(&app, "s1", "shell", long).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(call.await.unwrap(), stopped);
    let list = ok(&app, "list", json!({})).await;
    assert!(
        list.contains("shells: main (idle), server (running)"),
        "{list}"
    );
    let list = text_in("s2", "list", json!({})).await;
    assert!(list.contains("shells: main (running)"), "{list}");

    // What it wrote until then comes with the session's next call of the shell, once.
    assert_eq!(
        ok(&app, "shell_wait", wait.clone()).await,
        format!("{header}started\n^C\n[exit code 130]\n\n{idle}")
    );
    assert_eq!(ok(&app, "shell_wait", wait.clone()).await, idle);

    // The same for waits and sends, and with a new command next.
    ok(&app, "shell", run("sleep 100", "main", 1)).await;
    let long_wait = json!({ "environment": "dev", "timeout": 60 });
    let call = waiting("shell_wait", long_wait.clone());
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        cancel(&app, "s1", "shell_wait", long_wait).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(call.await.unwrap(), stopped);
    assert_eq!(
        ok(&app, "shell", run("echo next", "main", 1)).await,
        format!("{header}^C\n[exit code 130]\n\nnext\n[exit code 0]")
    );
    ok(&app, "shell", run("read", "main", 1)).await;
    let send = json!({ "environment": "dev", "text": "y", "timeout": 60 });
    let call = waiting("shell_send", send.clone());
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        cancel(&app, "s1", "shell_send", send).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(call.await.unwrap(), stopped);
    assert_eq!(
        ok(&app, "shell_wait", wait.clone()).await,
        format!("{header}^C\n[exit code 130]\n\n{idle}")
    );

    // A cancel that comes before the provider started the command: it's interrupted once it has.
    incus.set_slow(Some(Duration::from_millis(300)));
    let slow = run("echo slow\nsleep 100\necho rest", "main", 60);
    let call = waiting("shell", slow.clone());
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(
        cancel(&app, "s1", "shell", slow).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(call.await.unwrap(), stopped);
    assert_eq!(
        ok(&app, "shell_wait", wait.clone()).await,
        format!("{header}slow\n^C\n[exit code 130]\n\n{idle}")
    );
    incus.set_slow(Some(Duration::ZERO));

    // One that comes before its call: the call doesn't run, a later one does.
    let early = run("echo early", "main", 60);
    assert_eq!(
        cancel(&app, "s1", "shell", early.clone()).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(tool(&app, "shell", early.clone()).await, stopped);
    assert_eq!(ok(&app, "shell_wait", wait.clone()).await, idle);
    assert_eq!(ok(&app, "shell", early).await, "early\n[exit code 0]");

    // A command that ended already is left alone (no Ctrl-C, no report); so is a closed shell.
    let done = run("echo done", "main", 1);
    ok(&app, "shell", done.clone()).await;
    assert_eq!(
        cancel(&app, "s1", "shell", done).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(ok(&app, "shell_wait", wait.clone()).await, idle);
    assert_eq!(
        ok(&app, "shell", run("echo new", "main", 1)).await,
        "new\n[exit code 0]"
    );
    let gone = json!({ "environment": "dev", "shell": "gone" });
    assert_eq!(
        cancel(&app, "s1", "shell_wait", gone).await,
        StatusCode::NO_CONTENT
    );

    // A call cut off without a cancel (the agent restarting): the command goes on, and what the
    // call would have got comes with the next one.
    let cut = run("echo before\nsleep 100", "main", 1);
    assert!(
        tokio::time::timeout(Duration::from_millis(300), tool(&app, "shell", cut))
            .await
            .is_err()
    );
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert_eq!(
        ok(&app, "shell_wait", wait.clone()).await,
        "[the last call of this shell was cut off before it answered; what the shell had for \
         it:]\nbefore\n[still running after 1 s: environment_shell_wait waits for more, \
         environment_shell_send gives it input or interrupts it]\n\n[still running after 1 s: \
         environment_shell_wait waits for more, environment_shell_send gives it input or \
         interrupts it]"
    );
    ok(&app, "shell_close", json!({ "environment": "dev" })).await;

    // Other tools have nothing to cancel, bad input is only logged, unknown tools are 404s.
    assert_eq!(
        cancel(&app, "s1", "list", json!({})).await,
        StatusCode::NO_CONTENT
    );
    let bad = json!({ "vm": "dev", "command": "ls" });
    assert_eq!(
        cancel(&app, "s1", "shell", bad).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        cancel(&app, "s1", "nope", json!({})).await,
        StatusCode::NOT_FOUND
    );
    let (status, _) = request(
        &app,
        "POST",
        "/ai/v1/tools/shell/cancel",
        &[],
        Some(json!({ "input": {}, "session": "s1" })),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // The background command and the other session's are still running.
    let list = ok(&app, "list", json!({})).await;
    assert!(list.contains("server (running)"), "{list}");
    let list = text_in("s2", "list", json!({})).await;
    assert!(list.contains("shells: main (running)"), "{list}");
}

#[tokio::test]
async fn reads_writes_and_edits_files() {
    let incus = TestProvider::new("Incus", &["dev"]);
    let (app, _, _) = setup(&[("environment-incus", &incus)]).await;
    let at = |path: &str| json!({ "environment": "dev", "path": path });

    let write = json!({ "environment": "dev", "path": "/root/app/notes.txt", "content": "one\ntwo\ntwo\n" });
    assert_eq!(
        ok(&app, "write_file", write).await,
        "wrote /root/app/notes.txt"
    );
    assert_eq!(
        incus.file("dev", "/root/app/notes.txt").unwrap(),
        b"one\ntwo\ntwo\n"
    );
    assert_eq!(
        ok(&app, "read_file", at("/root/app/notes.txt")).await,
        "     1\tone\n     2\ttwo\n     3\ttwo\n"
    );
    let part =
        json!({ "environment": "dev", "path": "/root/app/notes.txt", "offset": 2, "limit": 1 });
    assert_eq!(
        ok(&app, "read_file", part).await,
        "     2\ttwo\n[lines 2-2 of 3: read on with offset 3]"
    );
    assert_eq!(
        ok(&app, "read_file", at("/root")).await,
        "/root is a directory: app"
    );

    let edit = |old: &str, all: bool| json!({ "environment": "dev", "path": "/root/app/notes.txt", "old_text": old, "new_text": "2", "replace_all": all });
    assert!(
        fails(&app, "edit_file", edit("two", false))
            .await
            .contains("2 times")
    );
    assert!(
        fails(&app, "edit_file", edit("three", false))
            .await
            .contains("isn't in")
    );
    assert_eq!(
        ok(&app, "edit_file", edit("two", true)).await,
        "edited /root/app/notes.txt: 2 replacements"
    );
    assert_eq!(
        incus.file("dev", "/root/app/notes.txt").unwrap(),
        b"one\n2\n2\n"
    );

    assert_eq!(
        fails(&app, "read_file", at("/nope")).await,
        "/nope doesn't exist"
    );
    assert_eq!(
        fails(&app, "read_file", at("nope")).await,
        "\"nope\" isn't an absolute path"
    );
    // Files up to the limit get through the core and the provider (axum's default is 2 MB).
    let big = "a".repeat(MAX_FILE_BYTES as usize);
    let write = json!({ "environment": "dev", "path": "/big", "content": big });
    assert_eq!(ok(&app, "write_file", write).await, "wrote /big");
    assert_eq!(
        incus.file("dev", "/big").unwrap().len(),
        MAX_FILE_BYTES as usize
    );
    let edit = json!({ "environment": "dev", "path": "/big", "old_text": "aaaa", "new_text": "b", "replace_all": true });
    ok(&app, "edit_file", edit).await;
    let over = json!({ "environment": "dev", "path": "/big", "content": "a".repeat(MAX_FILE_BYTES as usize + 1) });
    assert!(fails(&app, "write_file", over).await.contains("more than"));

    let over_dir = json!({ "environment": "dev", "path": "/root", "content": "x" });
    let error = fails(&app, "write_file", over_dir).await;
    assert_eq!(error, "couldn't write /root: /root is a directory");
}

#[tokio::test]
async fn reads_images_as_images() {
    let incus = TestProvider::new("Incus", &["dev"]);
    let (app, _, _) = setup(&[("environment-incus", &incus)]).await;
    let at = |path: &str| json!({ "environment": "dev", "path": path });

    let png: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\x03\x20\0\0\x02\x58\x08\x06\0\0\0";
    let jpeg: &[u8] = b"\xff\xd8\xff\xe0\0\x10JFIF\0\x01\x01\0\0\x01\0\x01\0\0\
                        \xff\xff\xc0\0\x11\x08\x02\x80\x01\xe0\x03\x01\x22\0";
    let gif: &[u8] = b"GIF89a\x10\0\x20\0\xf7\0\0";
    let webp: &[u8] = b"RIFF\0\0\0\0WEBPVP8 \0\0\0\0\x30\x01\0\x9d\x01\x2a\x40\x01\xf0\0";
    // By the content, not the name: the GIF is called .txt.
    let images = [
        (
            "/root/shot.png",
            png,
            "image/png",
            "PNG image, 800x600 pixels, 29 B",
        ),
        (
            "/root/photo.jpg",
            jpeg,
            "image/jpeg",
            "JPEG image, 480x640 pixels, 34 B",
        ),
        (
            "/root/notes.txt",
            gif,
            "image/gif",
            "GIF image, 16x32 pixels, 13 B",
        ),
        (
            "/root/pic.webp",
            webp,
            "image/webp",
            "WEBP image, 320x240 pixels, 30 B",
        ),
    ];
    for (path, bytes, mime_type, what) in images {
        incus.put_file("dev", path, bytes);
        // Offset and limit don't apply to an image.
        let input = json!({ "environment": "dev", "path": path, "offset": 5, "limit": 1 });
        for input in [at(path), input] {
            let output = output(&app, "read_file", input).await;
            assert!(!output.is_error, "{path}");
            assert_eq!(
                output.content,
                [
                    Content::Text {
                        text: format!("{path}: {what}")
                    },
                    Content::image(mime_type, STANDARD.encode(bytes)),
                ]
            );
        }
    }

    // Named like an image, but text: read as text.
    incus.put_file("dev", "/root/fake.png", b"not a png\n");
    assert_eq!(
        ok(&app, "read_file", at("/root/fake.png")).await,
        "     1\tnot a png\n"
    );
    // Other binary files are refused, as are images over the limit.
    incus.put_file("dev", "/root/a.bin", b"\0\x01\x02");
    assert_eq!(
        fails(&app, "read_file", at("/root/a.bin")).await,
        "/root/a.bin is a binary file (3 bytes)"
    );
    let mut big = png.to_vec();
    big.resize(MAX_FILE_BYTES as usize + 1, 0);
    incus.put_file("dev", "/root/big.png", &big);
    assert!(
        fails(&app, "read_file", at("/root/big.png"))
            .await
            .contains("is too big")
    );
    // edit_file still refuses an image.
    let edit = json!({ "environment": "dev", "path": "/root/notes.txt", "old_text": "GIF", "new_text": "PNG" });
    let error = fails(&app, "edit_file", edit).await;
    assert!(error.contains("binary file"), "{error}");
    assert_eq!(incus.file("dev", "/root/notes.txt").unwrap(), gif);
}

#[tokio::test]
async fn routes_names_to_their_provider_and_shows_whats_unavailable() {
    let a = TestProvider::new("A", &["shared", "alpha"]);
    let b = TestProvider::new("B", &["shared", "beta"]);
    let c = TestProvider::new("C", &["gamma"]);
    let (app, registry, packages) = setup(&[("a", &a), ("b", &b), ("c", &c)]).await;

    // The page's list: for the signed-in user in person.
    let user = [("x-brxsys-user", "1")];
    let (status, snapshot) = request(&app, "GET", "/api/environments", &user, None).await;
    assert_eq!(status, StatusCode::OK);
    let names: Vec<(&str, &str)> = snapshot["environments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|view| {
            (
                view["name"].as_str().unwrap(),
                view["provider"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        names,
        [
            ("alpha", "a"),
            ("beta", "b"),
            ("gamma", "c"),
            ("shared", "a"),
            ("shared", "b")
        ]
    );
    let clash = &snapshot["environments"][4];
    assert_eq!(clash["status"], "error");
    assert!(
        clash["conflict"]
            .as_str()
            .unwrap()
            .contains("A (a) has an environment called shared")
    );
    assert_eq!(snapshot["providers"][0]["create_url"], "/create");
    assert!(snapshot["environments"][0].get("screen_url").is_none());

    // An environment with a screen: its screen page is passed on, for other packages to embed.
    c.set_desktop("gamma", true);
    registry.refresh().await;
    let (_, snapshot) = request(&app, "GET", "/api/environments", &user, None).await;
    let gamma = &snapshot["environments"][2];
    assert_eq!(gamma["capabilities"]["desktop"], true);
    assert_eq!(gamma["screen_url"], "/environments/gamma/screen-only");
    let for_user = [("x-brxsys-user", "1"), ("x-brxsys-for-user", "1")];
    let (status, _) = request(&app, "GET", "/api/environments", &for_user, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // The name's owner gets the calls.
    let write = json!({ "environment": "shared", "path": "/x", "content": "a" });
    ok(&app, "write_file", write).await;
    assert!(a.file("shared", "/x").is_some() && b.file("shared", "/x").is_none());
    let write = json!({ "environment": "beta", "path": "/x", "content": "b" });
    ok(&app, "write_file", write).await;
    assert_eq!(b.file("beta", "/x").unwrap(), b"b");

    // A new environment is found without waiting for the next refresh.
    b.add("delta");
    let run = json!({ "environment": "delta", "command": "echo new" });
    assert_eq!(ok(&app, "shell", run).await, "new\n[exit code 0]");

    // Names, for the providers' create forms.
    let check = |name: &str| {
        let app = app.clone();
        let path = format!("/env/v1/names/{name}");
        async move {
            request(&app, "GET", &path, &[("x-brxsys-source-pkg", "b")], None)
                .await
                .1
        }
    };
    assert_eq!(
        check("free").await,
        json!({ "name": "free", "available": true })
    );
    let taken = check("gamma").await;
    assert_eq!(taken["available"], false);
    assert_eq!(taken["owner"], "c");
    assert_eq!(
        taken["error"],
        "gamma is taken: C (c) has an environment with that name"
    );
    let invalid = check("Bad").await;
    assert_eq!(invalid["available"], false);
    assert!(invalid["error"].as_str().unwrap().starts_with("a name is"));

    // C goes down: its environment stays, unavailable, with why.
    packages.lock().unwrap().insert("c".into(), None);
    registry.refresh().await;
    let list = ok(&app, "list", json!({})).await;
    assert!(
        list.contains("- gamma: unavailable, provider C (c), test, 1 files, commands can't run, C can't be reached: c isn't running"),
        "{list}"
    );
    assert!(
        list.contains("[the provider C (c) can't be reached: c isn't running]"),
        "{list}"
    );
    let run = json!({ "environment": "gamma", "command": "echo hi" });
    assert_eq!(
        fails(&app, "shell", run).await,
        "gamma is unavailable: C can't be reached: c isn't running"
    );
    assert_eq!(check("gamma").await["owner"], "c");

    // When A is uninstalled, B's `shared` is the one.
    packages.lock().unwrap().remove("a");
    registry.refresh().await;
    let write = json!({ "environment": "shared", "path": "/y", "content": "b" });
    ok(&app, "write_file", write).await;
    assert!(b.file("shared", "/y").is_some());
}
