//! The provider API's answers (see `brxsys-provider-api`): `POST /ai/v1/messages`, streamed as
//! server-sent events while the Ollama server answers.

use std::{convert::Infallible, time::Duration};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::StatusCode,
    response::{
        IntoResponse, Response,
        sse::{Event as SseEvent, KeepAlive, Sse},
    },
    routing::post,
};
use brxsys_provider_api::{ContentBlock, Event, MESSAGES_PATH, MessagesRequest, Role};
use futures_util::{StreamExt, stream};
use tokio::sync::mpsc;

use crate::{
    AppState,
    models::Spec,
    ollama::{self, Failure},
    request,
    server::Settings,
    stream::Reply,
};

/// The biggest request the messages route takes. The agent sends the whole conversation each
/// time, with every earlier image's bytes in base64, so a chat with a few screenshots is well
/// past axum's default of 2 MB.
const MAX_BODY_BYTES: usize = 64 * 1024 * 1024;
/// How long the server may take to say what a model is.
const SHOW_TIMEOUT: Duration = Duration::from_secs(30);

pub fn router() -> Router<AppState> {
    Router::new().route(
        MESSAGES_PATH,
        post(messages).layer(DefaultBodyLimit::max(MAX_BODY_BYTES)),
    )
}

async fn messages(State(state): State<AppState>, Json(request): Json<MessagesRequest>) -> Response {
    if !ends_with_user(&request) {
        return refuse(
            StatusCode::BAD_REQUEST,
            "the conversation must end with a user message with text, images or tool results",
        );
    }
    let Some(settings) = state.server.settings() else {
        return refuse(
            StatusCode::SERVICE_UNAVAILABLE,
            "the provider has no Ollama server: set its address in the provider's settings",
        );
    };

    // The answer runs on its own and stops when the caller goes away: the response's stream is
    // dropped, and with it the receiver.
    let (tx, rx) = mpsc::channel(64);
    tokio::spawn(async move {
        // Dropping the answer drops Ollama's response, which makes it stop generating.
        tokio::select! {
            () = answer(&state, &settings, &request, &tx) => {}
            () = tx.closed() => tracing::debug!("the caller left"),
        }
    });
    let events = stream::unfold(rx, |mut rx| async move {
        let event = rx.recv().await?;
        let sse = SseEvent::default()
            .event(event.name())
            .data(serde_json::to_string(&event).expect("events serialize"));
        Some((Ok::<_, Infallible>(sse), rx))
    });
    Sse::new(events)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
        .into_response()
}

fn refuse(status: StatusCode, message: &str) -> Response {
    (status, Json(serde_json::json!({ "error": message }))).into_response()
}

fn ends_with_user(request: &MessagesRequest) -> bool {
    request.messages.last().is_some_and(|last| {
        last.role == Role::User
            && last.content.iter().any(|block| match block {
                ContentBlock::Text { text } => !text.trim().is_empty(),
                ContentBlock::Image { .. } | ContentBlock::ToolResult { .. } => true,
                _ => false,
            })
    })
}

/// Answers the request onto `tx`, ending with `stop` or `error`.
async fn answer(
    state: &AppState,
    settings: &Settings,
    request: &MessagesRequest,
    tx: &mpsc::Sender<Event>,
) {
    let response = match ask(state, settings, request).await {
        Ok(response) => response,
        Err(failure) => {
            tracing::info!(reason = failure.message, "the server refused");
            let _ = tx.send(failure.event()).await;
            return;
        }
    };
    let mut bytes = response.bytes_stream();
    let mut reply = Reply::default();
    loop {
        let message = match bytes.next().await {
            Some(Ok(chunk)) => {
                reply.push(&chunk);
                while let Some(events) = reply.next_events() {
                    for event in events {
                        let last = event.is_last();
                        if tx.send(event).await.is_err() || last {
                            return;
                        }
                    }
                }
                continue;
            }
            Some(Err(err)) => format!(
                "the Ollama server's answer broke off: {}",
                ollama::reason(&err)
            ),
            None => "the Ollama server's answer ended early".to_owned(),
        };
        let _ = tx.send(Event::error(message, true)).await;
        return;
    }
}

async fn ask(
    state: &AppState,
    settings: &Settings,
    request: &MessagesRequest,
) -> Result<reqwest::Response, Failure> {
    let address = &settings.address;
    let show = state
        .api
        .show(address, &request.model, SHOW_TIMEOUT)
        .await?;
    let model =
        Spec::new(&request.model, show, settings.context_length, None).ok_or_else(|| Failure {
            status: Some(StatusCode::BAD_REQUEST),
            message: format!("{} can't chat", request.model),
        })?;
    tracing::debug!(
        session = request.session,
        model = model.id,
        messages = request.messages.len(),
        num_ctx = model.num_ctx,
        "answering"
    );
    let body = request::body(request, &model);
    state.api.chat(address, &body).await
}

#[cfg(test)]
mod tests {
    use axum::body::{Body, to_bytes};
    use brxsys_provider_api::{StopReason, sse};
    use serde_json::{Value, json};
    use tower::ServiceExt;

    use super::*;
    use crate::tests::{Answer, FakeOllama, state, state_with};

    fn hello(model: &str) -> Value {
        json!({
            "model": model,
            "effort": "low",
            "tools": [{"name": "shell", "description": "Runs a command.", "input_schema": {"type": "object"}}],
            "messages": [{"role": "user", "content": [{"type": "text", "text": "Hi"}]}],
        })
    }

    async fn send(state: &AppState, body: &Value) -> Response {
        let request = axum::http::Request::post(MESSAGES_PATH)
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        router()
            .with_state(state.clone())
            .oneshot(request)
            .await
            .unwrap()
    }

    /// The status, and the events or the error it answered with.
    async fn post(state: &AppState, body: &Value) -> (StatusCode, Vec<Event>, Value) {
        let response = send(state, body).await;
        let status = response.status();
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        if status != StatusCode::OK {
            return (status, Vec::new(), serde_json::from_slice(&bytes).unwrap());
        }
        let mut parser = sse::Decoder::default();
        parser.push(&bytes);
        let events = std::iter::from_fn(|| parser.next_event()).collect();
        (status, events, Value::Null)
    }

    fn message(event: &Event) -> (&str, bool) {
        match event {
            Event::Error {
                message, retryable, ..
            } => (message, *retryable),
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn answers_through_the_server() {
        let fake = FakeOllama::start().await;
        let (state, _dir) = state_with(&fake, Some(16_384)).await;
        fake.answer(Answer::ok(
            "{\"message\":{\"content\":\"Hello.\"},\"done\":false}\n{\"done\":true,\"done_reason\":\"stop\"}\n",
        ));
        let (status, events, _) = post(&state, &hello("gpt-oss:20b")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            events[0],
            Event::Text {
                text: "Hello.".into()
            }
        );
        assert_eq!(
            events.last(),
            Some(&Event::Stop {
                reason: StopReason::EndTurn
            })
        );
        let sent = fake.chats().pop().unwrap();
        assert_eq!(sent["model"], "gpt-oss:20b");
        assert_eq!(sent["think"], "low");
        assert_eq!(sent["options"]["num_ctx"], 16_384);
        assert_eq!(sent["tools"][0]["function"]["name"], "shell");

        // One that can't use tools isn't sent any.
        fake.answer(Answer::ok("{\"done\":true}\n"));
        post(&state, &hello("llava:latest")).await;
        assert!(fake.chats().pop().unwrap().get("tools").is_none());
    }

    #[tokio::test]
    async fn says_what_went_wrong() {
        let (none, _dir) = state();
        let (status, _, body) = post(&none, &hello("m")).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(body["error"].as_str().unwrap().contains("settings"));

        let fake = FakeOllama::start().await;
        let (state, _dir) = state_with(&fake, None).await;
        let mut empty = hello("gpt-oss:20b");
        empty["messages"][0]["content"] = json!([{"type": "text", "text": " "}]);
        assert_eq!(post(&state, &empty).await.0, StatusCode::BAD_REQUEST);

        let (_, events, _) = post(&state, &hello("gone:1b")).await;
        let (text, retryable) = message(&events[0]);
        assert!(text.contains("model 'gone:1b' not found") && !retryable);

        let long = "{\"error\":\"the input length exceeds the context length\"}";
        fake.answer(Answer::error(400, long));
        let (_, events, _) = post(&state, &hello("gpt-oss:20b")).await;
        let (text, retryable) = message(&events[0]);
        assert!(text.contains("raise the context length") && !retryable);

        fake.answer(Answer::error(503, "{\"error\":\"server busy\"}"));
        let (_, events, _) = post(&state, &hello("gpt-oss:20b")).await;
        assert!(message(&events[0]).1);

        fake.answer(Answer::ok(
            "{\"message\":{\"content\":\"Par\"},\"done\":false}\n",
        ));
        let (_, events, _) = post(&state, &hello("gpt-oss:20b")).await;
        assert_eq!(events.len(), 2);
        assert_eq!(
            message(&events[1]),
            ("the Ollama server's answer ended early", true)
        );
    }

    #[tokio::test]
    async fn stops_the_server_when_the_caller_leaves() {
        let fake = FakeOllama::start().await;
        let (state, _dir) = state_with(&fake, None).await;
        let line = "{\"message\":{\"content\":\"Hel\"},\"done\":false}\n";
        let closed = fake.answer(Answer::ok(line).held());
        let response = send(&state, &hello("gpt-oss:20b")).await;
        let mut body = response.into_body().into_data_stream();
        let first = body.next().await.unwrap().unwrap();
        assert!(String::from_utf8_lossy(&first).contains("Hel"));
        drop(body);
        tokio::time::timeout(Duration::from_secs(5), closed.notified())
            .await
            .expect("Ollama's response was dropped");
    }

    #[tokio::test]
    async fn takes_requests_with_several_images() {
        let (state, _dir) = state();
        let mut body = hello("m");
        for (size, status) in [
            (10 * 1024 * 1024, StatusCode::SERVICE_UNAVAILABLE),
            (MAX_BODY_BYTES, StatusCode::PAYLOAD_TOO_LARGE),
        ] {
            body["messages"][0]["content"] =
                json!([{"type": "image", "media_type": "image/png", "data": "A".repeat(size)}]);
            assert_eq!(send(&state, &body).await.status(), status);
        }
    }
}
