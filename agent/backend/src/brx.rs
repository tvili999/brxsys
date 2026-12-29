//! The agent's tool for calling the system's packages over HTTP, e.g. the kanban's API, as the
//! model sees it: `brx_request`. The call goes through the system as this package, made for the
//! session's user and naming the session (see the system's proxy), so the package sees who it's
//! for and which session acted. The package's token stays here, out of the chat, and no VM is
//! needed. It reaches only `/pkg/<package>/…`, nothing else of the system or the internet: it
//! doesn't follow redirects, and the agent's own API refuses its calls (see [`refuse_own_calls`]),
//! so a model can't change its own session's approvals or sessions with it. The same goes for
//! every other package's call made for a user, e.g. `curl` from a VM with its environment
//! provider's key.

use std::{sync::LazyLock, time::Duration};

use axum::{
    extract::Request,
    http::StatusCode,
    middleware::Next,
    response::{IntoResponse, Response},
};
use brxsys_tool_api::{ToolDefinition, ToolOutput};
use reqwest::{Method, Url, header::LOCATION, redirect};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::system_api::SystemApi;

/// What the tools' names start with, as a package's name would.
pub const NAME: &str = "brx";
/// The headers the system reads to make a package's call for a user, and to pass on the session.
pub const FOR_USER: &str = "brxsys-for-user";
pub const SESSION: &str = "brxsys-session";
/// Marks the tool's calls, so the agent's own API can refuse them (see [`refuse_own_calls`]).
pub const FROM_TOOL: &str = "brxsys-agent-tool";
/// What the system adds to a package's call made for a user (as opposed to the user in a
/// package's page, or a package acting as itself).
pub const MADE_FOR_USER: &str = "x-brxsys-for-user";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// A call that takes longer is given up.
const TIMEOUT: Duration = Duration::from_secs(120);
/// What an answer's body is cut to, for the model.
const MAX_BODY_BYTES: usize = 30_000;
/// How much of an answer is read at most; the rest isn't waited for.
const MAX_READ_BYTES: usize = 1_000_000;
/// What stands for the package's token if an answer repeats it, e.g. a package that echoes the
/// request's headers.
const REDACTED: &str = "[the agent's token]";

/// The tool's own client: it doesn't follow redirects, since only the first URL is checked to stay
/// in the package. A redirect is shown to the model as it is.
static CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .redirect(redirect::Policy::none())
        .build()
        .expect("failed to build the HTTP client")
});
const METHODS: [&str; 5] = ["GET", "POST", "PUT", "PATCH", "DELETE"];

pub fn definitions() -> Vec<ToolDefinition> {
    vec![ToolDefinition {
        name: "request".into(),
        description: "Call a package's HTTP API on the brxsys system, e.g. the kanban's, as the \
                      user of this session: the package sees that user, and that this session \
                      made the call. Reaches only the system's packages, at \
                      /pkg/<package><path>. Returns the status and the body, cut short when \
                      long."
            .into(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "package": {
                    "type": "string",
                    "description": "The package's name, e.g. kanban.",
                },
                "method": { "type": "string", "enum": METHODS },
                "path": {
                    "type": "string",
                    "description": "The path in the package, with the query if any, e.g. \
                                    /api/tasks/42.",
                },
                "body": {
                    "type": "object",
                    "description": "A JSON body, for POST, PUT and PATCH: an object, not a \
                                    string of JSON.",
                },
            },
            "required": ["package", "method", "path"],
            "additionalProperties": false,
        }),
        requires_approval: false,
    }]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RequestInput {
    package: String,
    method: String,
    path: String,
    #[serde(default)]
    body: Option<Value>,
}

/// Runs the tool for the session `session` of `user`.
pub async fn call(
    api: &SystemApi,
    user: i64,
    session: i64,
    name: &str,
    input: Value,
) -> ToolOutput {
    if name != "request" {
        return ToolOutput::error(format!("there's no tool called {name}"));
    }
    if !input.is_object() {
        return ToolOutput::error(
            "invalid input: give an object with package, method, path and an optional body",
        );
    }
    let input: RequestInput = match serde_json::from_value(input) {
        Ok(input) => input,
        Err(err) => return ToolOutput::error(format!("invalid input: {err}")),
    };
    request(api, user, session, input)
        .await
        .unwrap_or_else(ToolOutput::error)
}

async fn request(
    api: &SystemApi,
    user: i64,
    session: i64,
    input: RequestInput,
) -> Result<ToolOutput, String> {
    let (system, token) = api.system()?;
    let url = package_url(system, &input.package, &input.path)?;
    let body = json_body(input.body)?;
    let method = input.method.trim().to_ascii_uppercase();
    if !METHODS.contains(&method.as_str()) {
        return Err(format!("method must be one of {}", METHODS.join(", ")));
    }
    let method = Method::from_bytes(method.as_bytes()).map_err(|err| err.to_string())?;
    let mut request = CLIENT
        .request(method, url)
        .timeout(TIMEOUT)
        .bearer_auth(token)
        .header(FOR_USER, user)
        .header(SESSION, session)
        .header(FROM_TOOL, NAME);
    if let Some(body) = &body {
        request = request.json(body);
    }
    let mut response = request
        .send()
        .await
        .map_err(|err| describe(&input.package, &err))?;
    let status = response.status();
    let location = response
        .headers()
        .get(LOCATION)
        .map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned());
    // Read up to the limit, so a huge answer doesn't fill the memory. A body that breaks off or
    // stalls past the timeout still gives what came, with the status.
    let mut bytes = Vec::new();
    let mut whole = true;
    let mut broken = None;
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => bytes.extend_from_slice(&chunk),
            Ok(None) => break,
            Err(err) => {
                broken = Some(describe(&input.package, &err));
                break;
            }
        }
        if bytes.len() > MAX_READ_BYTES {
            bytes.truncate(MAX_READ_BYTES);
            whole = false;
            break;
        }
    }
    let text = match serde_json::from_slice::<Value>(&bytes) {
        Ok(json) if whole && broken.is_none() => {
            serde_json::to_string_pretty(&json).unwrap_or_default()
        }
        _ => String::from_utf8_lossy(&bytes).into_owned(),
    };
    let mut head = status.to_string();
    if let Some(location) = location {
        head += &format!("\nLocation: {location} (not followed)");
    }
    let mut text = cut(text, whole);
    if let Some(broken) = &broken {
        text += &format!(
            "\n\n[the answer broke off after {} bytes: {broken}]",
            bytes.len()
        );
    }
    let text = format!("{head}\n\n{text}").replace(token, REDACTED);
    Ok(match status.is_success() && broken.is_none() {
        true => ToolOutput::text(text),
        false => ToolOutput::error(text),
    })
}

/// The body to send. Models (or the providers between) sometimes pass the body as a string of
/// JSON instead of the object, which a package would get as a quoted string: such a string is
/// sent as the JSON it holds. Any other string is refused, and a `null` body is no body.
fn json_body(body: Option<Value>) -> Result<Option<Value>, String> {
    match body {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => match serde_json::from_str::<Value>(&text) {
            Ok(Value::Null) => Ok(None),
            Ok(Value::String(_)) | Err(_) => {
                Err("the body must be a JSON object, e.g. {\"title\": \"T\"}, not a string".into())
            }
            Ok(value) => Ok(Some(value)),
        },
        Some(value) => Ok(Some(value)),
    }
}

/// The URL of a path in a package, checked to stay in it: `..` or an encoded one can't climb out
/// to the system's own API.
fn package_url(system: &str, package: &str, path: &str) -> Result<Url, String> {
    let valid_name = !package.is_empty()
        && package
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if !valid_name {
        return Err(format!("{package:?} isn't a package's name"));
    }
    if !path.starts_with('/') {
        return Err("the path must start with /".into());
    }
    let prefix = format!("/pkg/{package}/");
    let url = Url::parse(&format!("{system}/pkg/{package}{path}"))
        .map_err(|err| format!("invalid path: {err}"))?;
    let base = Url::parse(system).map_err(|err| format!("invalid system URL: {err}"))?;
    let base_path = base.path().trim_end_matches('/');
    let inside = url.origin() == base.origin()
        && url
            .path()
            .strip_prefix(base_path)
            .is_some_and(|rest| rest.starts_with(&prefix));
    if !inside {
        return Err(format!("the path must stay in the package, under {prefix}"));
    }
    Ok(url)
}

fn cut(mut text: String, whole: bool) -> String {
    if !whole || text.len() > MAX_BODY_BYTES {
        let cut = text.floor_char_boundary(MAX_BODY_BYTES);
        text.truncate(cut);
        text.push_str("\n\n[cut: the answer was too long]");
    }
    text
}

/// Why a call failed, with the cause: reqwest's own message ("error sending request") alone
/// doesn't say.
fn describe(package: &str, err: &reqwest::Error) -> String {
    if err.is_timeout() {
        return format!(
            "{package} didn't answer in full within {} s: the call was given up",
            TIMEOUT.as_secs()
        );
    }
    let mut text = format!("couldn't reach {package}: {err}");
    let mut source = std::error::Error::source(err);
    while let Some(cause) = source {
        text += &format!(": {cause}");
        source = cause.source();
    }
    text
}

/// Refuses the tool's calls to the agent itself (by any of its names, installed or tunnelled),
/// and every other package's call made for a user: made as the user, they could raise a session's
/// approvals, approve its pending calls, or start and drive sessions, without the user. A
/// session's model could do that through the tool or through a VM (`curl` with its
/// environment provider's key and `Brxsys-For-User`). The user's own calls (the agent's page, a
/// user's API token) and a package acting as itself (the kanban's automations) aren't affected.
pub async fn refuse_own_calls(request: Request, next: Next) -> Response {
    if request.headers().contains_key(FROM_TOOL) {
        return (
            StatusCode::FORBIDDEN,
            "brx_request can't call the agent itself: use the agent's own tools.",
        )
            .into_response();
    }
    if request.headers().contains_key(MADE_FOR_USER) {
        return (
            StatusCode::FORBIDDEN,
            "the agent doesn't take a package's calls made for a user: only the user can act \
             as themselves here.",
        )
            .into_response();
    }
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use axum::{Json, Router, body::Bytes, http::HeaderMap, routing::any};

    use super::*;

    /// A system that answers every call with what it got: the method, path, headers and body.
    async fn echo_system() -> (String, Arc<Mutex<Vec<Value>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        let app = Router::new().fallback(any(
            move |method: Method, uri: axum::http::Uri, headers: HeaderMap, body: Bytes| {
                let log = Arc::clone(&log);
                async move {
                    let header = |name: &str| {
                        headers
                            .get(name)
                            .map(|value| value.to_str().unwrap().to_owned())
                    };
                    let got = json!({
                        "method": method.as_str(),
                        "path": uri.to_string(),
                        "auth": header("authorization"),
                        "for_user": header(FOR_USER),
                        "session": header(SESSION),
                        "from_tool": header(FROM_TOOL),
                        "body": String::from_utf8_lossy(&body),
                    });
                    log.lock().unwrap().push(got.clone());
                    if uri.path().ends_with("/redirect") {
                        let to = [(axum::http::header::LOCATION, "/api/tokens")];
                        return (axum::http::StatusCode::TEMPORARY_REDIRECT, to, "")
                            .into_response();
                    }
                    if uri.path().ends_with("/breaks") {
                        // Sends the head and a part of the body, then breaks off.
                        use futures_util::StreamExt;
                        let first = Ok::<_, std::io::Error>(Bytes::from_static(b"{\"partial\": "));
                        let stream = futures_util::stream::iter([first]).chain(
                            futures_util::stream::once(async {
                                tokio::time::sleep(Duration::from_millis(200)).await;
                                Err(std::io::Error::other("gone"))
                            }),
                        );
                        return axum::body::Body::from_stream(stream).into_response();
                    }
                    if uri.path().ends_with("/big") {
                        return "é".repeat(MAX_READ_BYTES).into_response();
                    }
                    let status = if uri.path().ends_with("/missing") {
                        axum::http::StatusCode::NOT_FOUND
                    } else {
                        axum::http::StatusCode::OK
                    };
                    (status, Json(got)).into_response()
                }
            },
        ));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        (url, seen)
    }

    fn text(output: &ToolOutput) -> &str {
        match &output.content[..] {
            [brxsys_tool_api::Content::Text { text }] => text,
            _ => panic!("no text in {output:?}"),
        }
    }

    #[tokio::test]
    async fn calls_as_the_sessions_user() {
        let (url, seen) = echo_system().await;
        let api = SystemApi::at(&url, "secret");
        let input = json!({
            "package": "kanban", "method": "post", "path": "/api/tasks?x=1",
            "body": {"title": "T"},
        });
        let output = call(&api, 3, 45, "request", input).await;
        assert!(!output.is_error, "{output:?}");
        assert!(text(&output).starts_with("200 OK\n\n{"));
        let got = seen.lock().unwrap().pop().unwrap();
        assert_eq!(got["method"], "POST");
        assert_eq!(got["path"], "/pkg/kanban/api/tasks?x=1");
        assert_eq!(got["auth"], "Bearer secret");
        assert_eq!(got["from_tool"], NAME);
        // The package echoed the token: the model doesn't see it.
        assert!(!text(&output).contains("secret"), "{}", text(&output));
        assert!(text(&output).contains("Bearer [the agent's token]"));
        assert_eq!(got["for_user"], "3");
        assert_eq!(got["session"], "45");
        assert_eq!(got["body"], r#"{"title":"T"}"#);

        let missing = json!({"package": "kanban", "method": "GET", "path": "/missing"});
        let output = call(&api, 3, 45, "request", missing).await;
        assert!(output.is_error && text(&output).starts_with("404 Not Found"));
        let got = seen.lock().unwrap().pop().unwrap();
        assert_eq!(got["body"], "");
    }

    #[tokio::test]
    async fn sends_a_string_of_json_as_the_json() {
        let (url, seen) = echo_system().await;
        let api = SystemApi::at(&url, "secret");
        let call_with = |body: Value| {
            let input = json!({
                "package": "kanban", "method": "PATCH", "path": "/api/tasks/7", "body": body,
            });
            call(&api, 3, 45, "request", input)
        };

        // The body as a string of JSON, as models sometimes send it: the package gets the object.
        let output = call_with(json!(r#"{"title": "Tâche"}"#)).await;
        assert!(!output.is_error, "{output:?}");
        let got = seen.lock().unwrap().pop().unwrap();
        assert_eq!(got["body"], r#"{"title":"Tâche"}"#);
        let output = call_with(json!(" [1, 2] ")).await;
        assert!(!output.is_error, "{output:?}");
        assert_eq!(seen.lock().unwrap().pop().unwrap()["body"], "[1,2]");

        // A null body, or a string holding null, is no body.
        for body in [json!(null), json!("null")] {
            let output = call_with(body).await;
            assert!(!output.is_error, "{output:?}");
            assert_eq!(seen.lock().unwrap().pop().unwrap()["body"], "");
        }

        // A string that isn't JSON (or is a JSON string) isn't sent.
        for body in [
            json!("title: T"),
            json!(""),
            json!(r#""{\"title\": \"T\"}""#),
        ] {
            let output = call_with(body.clone()).await;
            assert!(output.is_error, "{body}: {output:?}");
            assert!(
                text(&output).contains("must be a JSON object"),
                "{output:?}"
            );
        }
        assert!(seen.lock().unwrap().is_empty());
    }

    #[test]
    fn the_schema_asks_for_an_object_body() {
        let schema = &definitions()[0].input_schema;
        assert_eq!(schema["properties"]["body"]["type"], "object");
    }

    #[tokio::test]
    async fn stays_in_the_package() {
        let (url, seen) = echo_system().await;
        let api = SystemApi::at(&url, "secret");
        for (package, path) in [
            ("kanban", "/../../api/tokens"),
            ("kanban", "/%2e%2e/%2E%2E/api/tokens"),
            ("kanban", "api/tasks"),
            ("../api", "/tokens"),
            ("", "/x"),
        ] {
            let input = json!({"package": package, "method": "GET", "path": path});
            let output = call(&api, 1, 2, "request", input).await;
            assert!(output.is_error, "{package} {path} went through");
        }
        let input = json!({"package": "kanban", "method": "TRACE", "path": "/x"});
        assert!(call(&api, 1, 2, "request", input).await.is_error);
        assert!(seen.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn doesnt_follow_redirects() {
        let (url, seen) = echo_system().await;
        let api = SystemApi::at(&url, "secret");
        let input = json!({"package": "kanban", "method": "PUT", "path": "/redirect"});
        let output = call(&api, 1, 2, "request", input).await;
        assert!(output.is_error);
        assert!(
            text(&output)
                .starts_with("307 Temporary Redirect\nLocation: /api/tokens (not followed)"),
            "{}",
            text(&output)
        );
        // Only the first call was made.
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn reads_a_long_answer_only_in_part() {
        let (url, _) = echo_system().await;
        let api = SystemApi::at(&url, "secret");
        let input = json!({"package": "kanban", "method": "GET", "path": "/big"});
        let output = call(&api, 1, 2, "request", input).await;
        let text = text(&output);
        assert!(text.starts_with("200 OK") && text.ends_with("[cut: the answer was too long]"));
        assert!(text.len() < MAX_BODY_BYTES + 100);
    }

    #[tokio::test]
    async fn keeps_what_came_of_a_broken_answer() {
        let (url, _) = echo_system().await;
        let api = SystemApi::at(&url, "secret");
        let input = json!({"package": "kanban", "method": "GET", "path": "/breaks"});
        let output = call(&api, 1, 2, "request", input).await;
        let text = text(&output);
        assert!(output.is_error, "{text}");
        assert!(text.starts_with("200 OK\n\n{\"partial\": "), "{text}");
        assert!(
            text.contains("[the answer broke off after 12 bytes: "),
            "{text}"
        );
    }

    #[tokio::test]
    async fn says_what_is_wrong_with_the_input() {
        let api = SystemApi::at("http://127.0.0.1:9", "secret");
        let output = call(&api, 1, 2, "request", json!("GET /x")).await;
        assert!(text(&output).contains("give an object"), "{output:?}");
        let input = json!({"package": "k", "method": "GET", "path": "/x", "headers": {}});
        let output = call(&api, 1, 2, "request", input).await;
        assert!(
            text(&output).contains("unknown field `headers`"),
            "{output:?}"
        );
        // Nothing listens there: the cause is in the error.
        let input = json!({"package": "k", "method": "GET", "path": "/x"});
        let output = call(&api, 1, 2, "request", input).await;
        assert!(text(&output).contains("onnect"), "{output:?}");
    }

    #[tokio::test]
    async fn the_agent_refuses_its_own_tools_calls() {
        use tower::ServiceExt;
        let app = Router::new()
            .fallback(|| async { "ok" })
            .layer(axum::middleware::from_fn(refuse_own_calls));
        let call = |headers: &[(&str, &str)]| {
            let mut request = axum::http::Request::builder().uri("/api/sessions/1");
            for (name, value) in headers {
                request = request.header(*name, *value);
            }
            app.clone()
                .oneshot(request.body(axum::body::Body::empty()).unwrap())
        };
        let status = |response: Result<Response, _>| response.unwrap().status();
        // The tool's calls, and a package's call made for a user (e.g. from a VM).
        assert_eq!(
            status(call(&[(FROM_TOOL, NAME)]).await),
            StatusCode::FORBIDDEN
        );
        let for_user = [
            ("x-brxsys-user", "1"),
            ("x-brxsys-source-pkg", "environment-incus"),
            (MADE_FOR_USER, "1"),
        ];
        assert_eq!(status(call(&for_user).await), StatusCode::FORBIDDEN);
        // The user in the agent's page, and a package acting as itself, go through.
        let page = [("x-brxsys-user", "1"), ("x-brxsys-source-pkg", "agent")];
        assert_eq!(status(call(&page).await), StatusCode::OK);
        let package = [("x-brxsys-source-pkg", "kanban")];
        assert_eq!(status(call(&package).await), StatusCode::OK);
        assert_eq!(status(call(&[]).await), StatusCode::OK);
    }
}
