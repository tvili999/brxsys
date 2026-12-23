//! The app's UIs for the agent's chat (the UI part of `brxsys-tool-api`): what there is, with the
//! parameters each takes, and the values one of them shows. Their pages are in the frontend's
//! `src/ui/`. The list isn't secret: anyone may read it.

use std::{sync::LazyLock, time::Instant};

use axum::{
    Json, Router,
    extract::Path,
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use brxsys_tool_api::{Display, UI_PATH, UiCheck, UiDefinition};
use serde_json::{Value, json};

/// The values `value` can show.
const VALUES: [&str; 3] = ["version", "uptime", "user"];

static STARTED: LazyLock<Instant> = LazyLock::new(Instant::now);

type Error = (StatusCode, Json<Value>);

pub fn router() -> Router {
    LazyLock::force(&STARTED);
    Router::new()
        .route(UI_PATH, get(list))
        .route("/ai/v1/ui/value/check", post(check_value))
        .route("/api/values/{name}", get(value))
}

async fn list() -> Json<Vec<UiDefinition>> {
    Json(vec![
        UiDefinition {
            name: "value".into(),
            description: "A value of the demo app, as it is when the user looks: its version, \
                          how long it's been up, or who is signed in. For the middle of a \
                          sentence."
                .into(),
            params: json!({
                "type": "object",
                "properties": {
                    "name": {
                        "type": "string",
                        "description": "Which one: version, uptime or user.",
                    },
                },
                "required": ["name"],
                "additionalProperties": false,
            }),
            path: "/ui/value".into(),
            display: vec![Display::Inline],
            answers: false,
        },
        UiDefinition {
            name: "form".into(),
            description: "Asks the user a question, with a field for the answer. They answer \
                          with { \"text\": \"...\" }."
                .into(),
            params: json!({
                "type": "object",
                "properties": {
                    "question": { "type": "string", "minLength": 1, "maxLength": 500 },
                    "placeholder": {
                        "type": "string",
                        "maxLength": 100,
                        "description": "An example of an answer, shown in the empty field.",
                    },
                },
                "required": ["question"],
                "additionalProperties": false,
            }),
            path: "/ui/form".into(),
            display: vec![Display::Block],
            answers: true,
        },
    ])
}

/// What the schema doesn't say: whether there is such a value. The model reads the error, so it says
/// what to do instead. Not a 404, which would mean there's no check.
async fn check_value(Json(check): Json<UiCheck>) -> Result<StatusCode, Error> {
    let name = check.params["name"].as_str().unwrap_or_default();
    if VALUES.contains(&name) {
        return Ok(StatusCode::NO_CONTENT);
    }
    Err(error(
        StatusCode::BAD_REQUEST,
        format!("no value {name:?}; there are: {}", VALUES.join(", ")),
    ))
}

/// The value itself, asked by the page, as the user looking at it.
async fn value(Path(name): Path<String>, headers: HeaderMap) -> Result<Json<Value>, Error> {
    let value = match name.as_str() {
        "version" => env!("CARGO_PKG_VERSION").to_owned(),
        "uptime" => uptime(STARTED.elapsed().as_secs()),
        "user" => headers
            .get("x-brxsys-username")
            .and_then(|name| name.to_str().ok())
            .ok_or_else(|| error(StatusCode::UNAUTHORIZED, "nobody is signed in".into()))?
            .to_owned(),
        _ => return Err(error(StatusCode::NOT_FOUND, format!("no value {name:?}"))),
    };
    Ok(Json(json!({ "value": value })))
}

fn uptime(seconds: u64) -> String {
    match (seconds / 3600, seconds / 60 % 60) {
        (0, 0) => format!("{seconds} s"),
        (0, minutes) => format!("{minutes} min"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

fn error(status: StatusCode, error: String) -> Error {
    (status, Json(json!({ "error": error })))
}

#[cfg(test)]
mod tests {
    use axum::{
        body::{Body, to_bytes},
        http::{Request, header::CONTENT_TYPE},
    };
    use tower::ServiceExt;

    use super::*;

    async fn send(request: Request<Body>) -> (StatusCode, Value) {
        let response = router().oneshot(request).await.unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    async fn get(path: &str) -> (StatusCode, Value) {
        send(Request::get(path).body(Body::empty()).unwrap()).await
    }

    async fn check(name: &str) -> (StatusCode, Value) {
        let body = json!({ "params": { "name": name }, "session": "1", "user": 1 });
        let request = Request::post("/ai/v1/ui/value/check")
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        send(request).await
    }

    #[tokio::test]
    async fn lists_an_inline_one_and_a_form() {
        let (status, body) = get(UI_PATH).await;
        assert_eq!(status, StatusCode::OK);
        let uis: Vec<UiDefinition> = serde_json::from_value(body).unwrap();
        let [value, form] = &uis[..] else {
            panic!("{uis:?}")
        };
        assert_eq!((value.name.as_str(), value.answers), ("value", false));
        assert_eq!(value.display, [Display::Inline]);
        assert_eq!((form.name.as_str(), form.answers), ("form", true));
        assert_eq!(form.display, [Display::Block]);
    }

    #[tokio::test]
    async fn takes_every_value_it_shows_and_names_them_for_another() {
        for name in VALUES {
            assert_eq!(check(name).await.0, StatusCode::NO_CONTENT, "{name}");
        }
        let (status, body) = check("weather").await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(
            body["error"],
            "no value \"weather\"; there are: version, uptime, user"
        );
    }

    #[tokio::test]
    async fn gives_the_values() {
        let (status, body) = get("/api/values/version").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["value"], env!("CARGO_PKG_VERSION"));
        assert_eq!(get("/api/values/weather").await.0, StatusCode::NOT_FOUND);
        // As the user looking, who may be nobody.
        assert_eq!(get("/api/values/user").await.0, StatusCode::UNAUTHORIZED);
        let request = Request::get("/api/values/user")
            .header("x-brxsys-username", "alice")
            .body(Body::empty())
            .unwrap();
        assert_eq!(send(request).await.1["value"], "alice");
    }

    #[test]
    fn says_how_long_its_been_up() {
        assert_eq!(uptime(5), "5 s");
        assert_eq!(uptime(125), "2 min");
        assert_eq!(uptime(7_500), "2 h 5 min");
    }
}
