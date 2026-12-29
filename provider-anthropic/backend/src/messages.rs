//! The provider API's answers (see `brxsys-provider-api`): `POST /ai/v1/messages`, streamed as
//! server-sent events while the Anthropic API answers.

use std::{collections::HashMap, convert::Infallible, time::Duration};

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
use brxsys_provider_api::{
    ContentBlock, Effort, Event, MESSAGES_PATH, Message, MessagesRequest, Role, StopReason,
};
use futures_util::{StreamExt, stream};
use tokio::sync::mpsc;

use crate::{
    AppState, models,
    models::Spec,
    request,
    stream::{Reply, Sse as SseReader},
};

/// The biggest request the messages route takes. The agent sends the whole conversation each
/// time, with every earlier image's bytes in base64, so a chat with a few screenshots is well
/// past axum's default of 2 MB.
const MAX_BODY_BYTES: usize = 64 * 1024 * 1024;

pub fn router() -> Router<AppState> {
    Router::new().route(
        MESSAGES_PATH,
        post(messages).layer(DefaultBodyLimit::max(MAX_BODY_BYTES)),
    )
}

async fn messages(State(state): State<AppState>, Json(request): Json<MessagesRequest>) -> Response {
    let model = match check(&request) {
        Ok(model) => model,
        Err(message) => return refuse(StatusCode::BAD_REQUEST, &message),
    };
    let Some(key) = state.account.key() else {
        return refuse(
            StatusCode::SERVICE_UNAVAILABLE,
            "the provider has no Anthropic API key: add one in its settings",
        );
    };

    // The answer runs on its own and stops when the caller goes away: the response's stream is
    // dropped, and with it the receiver.
    let (tx, rx) = mpsc::channel(64);
    tokio::spawn(async move { answer(&state, &key, model, &request, &tx).await });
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

fn check(request: &MessagesRequest) -> Result<&'static Spec, String> {
    let model =
        models::find(&request.model).ok_or_else(|| format!("unknown model {:?}", request.model))?;
    if let Some(effort) = request.effort
        && !Effort::ALL.contains(&effort)
    {
        return Err(format!(
            "{} doesn't take effort {:?}",
            model.name,
            effort.as_str()
        ));
    }
    if let Some(tool) = request
        .tools
        .iter()
        .find(|tool| !valid_tool_name(&tool.name))
    {
        return Err(format!("invalid tool name {:?}", tool.name));
    }
    match request.messages.last() {
        Some(last)
            if last.role == Role::User
                && (!last.text().trim().is_empty()
                    || last.tool_results().next().is_some()
                    || has_image(last)) =>
        {
            Ok(model)
        }
        _ => Err(
            "the conversation must end with a user message with text, images or tool results"
                .into(),
        ),
    }
}

fn has_image(message: &Message) -> bool {
    message
        .content
        .iter()
        .any(|block| matches!(block, ContentBlock::Image { .. }))
}

/// What the API takes.
fn valid_tool_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Answers the request onto `tx`, ending with `stop` or `error`. Stops early when `tx`'s
/// receiver goes away (the caller left), which drops the API's response and so ends its request.
async fn answer(
    state: &AppState,
    key: &str,
    model: &Spec,
    request: &MessagesRequest,
    tx: &mpsc::Sender<Event>,
) {
    let session = request.session.as_deref();
    let original = request.branch_of.as_deref();
    if let (Some(original), Some(session)) = (original, session) {
        state.thinking.branch(original, session);
    }
    let mut kept = match session.or(original) {
        Some(session) => state.thinking.recall(session, &request.messages),
        None => HashMap::new(),
    };
    tracing::debug!(
        session,
        model = model.id,
        messages = request.messages.len(),
        thinking = kept.len(),
        "answering"
    );
    let response = loop {
        let body = request::body(request, model, &kept);
        let sent = tokio::select! {
            sent = state.api.messages(key, &body) => sent,
            () = tx.closed() => return,
        };
        match sent {
            Ok(response) => break response,
            // Thinking given back is refused when the conversation before it changed since it was
            // written (e.g. the system prompt or the tools): it's left out from now on. A request
            // refused for another reason is just refused again without it.
            Err(failure) if failure.refused_as_written() && !kept.is_empty() => {
                tracing::info!(
                    session,
                    reason = failure.message(),
                    "sending again without the kept thinking"
                );
                if let Some(session) = session {
                    state.thinking.forget(session);
                }
                kept.clear();
            }
            Err(failure) => {
                tracing::info!(session, reason = failure.message(), "the API refused");
                let _ = tx.send(failure.event).await;
                return;
            }
        }
    };

    let mut bytes = response.bytes_stream();
    let mut sse = SseReader::default();
    let mut reply = Reply::default();
    loop {
        let chunk = tokio::select! {
            chunk = bytes.next() => chunk,
            () = tx.closed() => return,
        };
        let message = match chunk {
            Some(Ok(chunk)) => {
                sse.push(&chunk);
                while let Some(event) = sse.next_event() {
                    for event in reply.feed(&event) {
                        if let (Event::Stop { reason }, Some(session)) = (&event, session)
                            && *reason == StopReason::ToolUse
                        {
                            state
                                .thinking
                                .keep(session, std::mem::take(&mut reply.blocks));
                        }
                        let last = event.is_last();
                        if tx.send(event).await.is_err() || last {
                            return;
                        }
                    }
                }
                continue;
            }
            Some(Err(err)) => format!("the Anthropic API's answer broke off: {err}"),
            None => "the Anthropic API's answer ended early".to_owned(),
        };
        let _ = tx.send(Event::error(message, true)).await;
        return;
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use axum::body::{Body, to_bytes};
    use brxsys_provider_api::{ErrorKind, Usage, sse};
    use serde_json::{Value, json};
    use tower::ServiceExt;

    use super::*;
    use crate::tests::{Answer, FakeApi, state};

    fn request(content: Value) -> MessagesRequest {
        serde_json::from_value(json!({
            "model": "claude-haiku-5-5",
            "messages": [{"role": "user", "content": content}],
        }))
        .unwrap()
    }

    #[test]
    fn takes_a_last_message_with_text_images_or_tool_results() {
        let image = json!({"type": "image", "media_type": "image/png", "data": "iVBORw0KGgo="});
        assert!(check(&request(json!([{"type": "text", "text": "hi"}]))).is_ok());
        assert!(check(&request(json!([image]))).is_ok());
        let result = json!({"type": "tool_result", "tool_use_id": "t1", "content": [image]});
        assert!(check(&request(json!([result]))).is_ok());
        assert!(check(&request(json!([{"type": "text", "text": " "}]))).is_err());
        let mut unknown = request(json!([{"type": "text", "text": "hi"}]));
        unknown.model = "claude-2".into();
        assert!(check(&unknown).is_err());
        assert!(valid_tool_name("environment_shell-2"));
        assert!(
            !valid_tool_name("a.b") && !valid_tool_name("") && !valid_tool_name(&"a".repeat(129))
        );
    }

    /// Posts a request to the route; the status and the events it answered with.
    async fn post(state: &AppState, body: Value) -> (StatusCode, Vec<Event>, Value) {
        let request = axum::http::Request::post(MESSAGES_PATH)
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let response = router()
            .with_state(state.clone())
            .oneshot(request)
            .await
            .unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        if !status.is_success() {
            let body = serde_json::from_slice(&bytes).unwrap_or_default();
            return (status, Vec::new(), body);
        }
        let mut decoder = sse::Decoder::default();
        decoder.push(&bytes);
        let events = std::iter::from_fn(|| decoder.next_event()).collect();
        (status, events, Value::Null)
    }

    fn conversation(messages: Value) -> Value {
        json!({
            "model": "claude-sonnet-5-5",
            "effort": "high",
            "system": "Be brief.",
            "session": "agent-session-7",
            "tools": [{"name": "shell", "description": "Runs a command.", "input_schema": {"type": "object"}}],
            "messages": messages,
        })
    }

    fn api_event(data: Value) -> String {
        format!(
            "event: {}\ndata: {data}\n\n",
            data["type"].as_str().unwrap()
        )
    }

    /// An answer that thinks, says "Looking." and calls `shell` as `id`.
    fn calls_a_tool(id: &str) -> String {
        [
            api_event(json!({"type": "message_start", "message": {"usage": {"input_tokens": 5, "output_tokens": 1}}})),
            api_event(json!({"type": "content_block_start", "index": 0, "content_block": {"type": "thinking", "thinking": "", "signature": ""}})),
            api_event(json!({"type": "content_block_delta", "index": 0, "delta": {"type": "thinking_delta", "thinking": "hm"}})),
            api_event(json!({"type": "content_block_delta", "index": 0, "delta": {"type": "signature_delta", "signature": format!("sig-{id}")}})),
            api_event(json!({"type": "content_block_stop", "index": 0})),
            api_event(json!({"type": "content_block_start", "index": 1, "content_block": {"type": "text", "text": ""}})),
            api_event(json!({"type": "content_block_delta", "index": 1, "delta": {"type": "text_delta", "text": "Looking."}})),
            api_event(json!({"type": "content_block_stop", "index": 1})),
            api_event(json!({"type": "content_block_start", "index": 2, "content_block": {"type": "tool_use", "id": id, "name": "shell", "input": {}}})),
            api_event(json!({"type": "content_block_delta", "index": 2, "delta": {"type": "input_json_delta", "partial_json": "{\"command\": \"ls\"}"}})),
            api_event(json!({"type": "content_block_stop", "index": 2})),
            api_event(json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"}, "usage": {"output_tokens": 20}})),
            api_event(json!({"type": "message_stop"})),
        ]
        .concat()
    }

    fn says_done() -> String {
        [
            api_event(json!({"type": "message_start", "message": {"usage": {"input_tokens": 9, "cache_read_input_tokens": 100, "output_tokens": 1}}})),
            api_event(json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}})),
            api_event(json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "Done."}})),
            api_event(json!({"type": "content_block_stop", "index": 0})),
            api_event(json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 3}})),
            api_event(json!({"type": "message_stop"})),
        ]
        .concat()
    }

    fn first_turn() -> Vec<Value> {
        vec![json!({"role": "user", "content": [{"type": "text", "text": "What's here?"}]})]
    }

    /// The first turn, the reply as the agent stores it, and the tool's result.
    fn second_turn() -> Vec<Value> {
        let mut messages = first_turn();
        messages.push(json!({"role": "assistant", "content": [
            {"type": "thinking", "thinking": "hm"},
            {"type": "text", "text": "Looking."},
            {"type": "tool_use", "id": "toolu_1", "name": "shell", "input": {"command": "ls"}},
        ]}));
        messages.push(json!({"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "toolu_1", "content": [{"type": "text", "text": "a.txt"}]},
        ]}));
        messages
    }

    #[tokio::test]
    async fn answers_through_the_api_and_gives_thinking_back() {
        let fake = FakeApi::start().await;
        let (state, _dir) = state(&fake.url);
        let (status, _, body) = post(&state, conversation(json!(first_turn()))).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(body["error"].as_str().unwrap().contains("API key"));
        assert!(fake.requests().is_empty());
        fake.set_key(&state, "sk-ant-good").await;

        fake.answer(Answer::stream(&calls_a_tool("toolu_1")));
        let (status, events, _) = post(&state, conversation(json!(first_turn()))).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            events,
            [
                Event::Thinking {
                    thinking: "hm".into()
                },
                Event::Text {
                    text: "Looking.".into()
                },
                Event::ToolUse {
                    id: "toolu_1".into(),
                    name: "shell".into(),
                    input: json!({"command": "ls"})
                },
                Event::Usage(Usage {
                    input: 5,
                    output: 20,
                    cache_read: 0,
                    cache_write: 0
                }),
                Event::Stop {
                    reason: StopReason::ToolUse
                },
            ]
        );
        let sent = fake.requests().pop().unwrap();
        assert_eq!(sent.path, "/v1/messages");
        assert_eq!(sent.key, "sk-ant-good");
        assert_eq!(sent.version, crate::anthropic::VERSION);
        assert_eq!(sent.body["model"], "claude-sonnet-5-5");
        assert_eq!(sent.body["output_config"], json!({"effort": "high"}));
        assert_eq!(sent.body["stream"], true);

        // The results go back with the reply as the API wrote it, signature and all.
        fake.answer(Answer::stream(&says_done()));
        let (_, events, _) = post(&state, conversation(json!(second_turn()))).await;
        assert_eq!(
            events.last(),
            Some(&Event::Stop {
                reason: StopReason::EndTurn
            })
        );
        assert!(events.contains(&Event::Usage(Usage {
            input: 9,
            output: 3,
            cache_read: 100,
            cache_write: 0
        })));
        let sent = fake.requests().pop().unwrap();
        assert_eq!(
            sent.body["messages"][1]["content"],
            json!([
                {"type": "thinking", "thinking": "hm", "signature": "sig-toolu_1"},
                {"type": "text", "text": "Looking."},
                {"type": "tool_use", "id": "toolu_1", "name": "shell", "input": {"command": "ls"}},
            ])
        );

        // Another conversation, or one without a session, has no thinking to give back.
        let mut other = conversation(json!(second_turn()));
        other["session"] = json!("agent-session-8");
        fake.answer(Answer::stream(&says_done()));
        post(&state, other).await;
        let sent = fake.requests().pop().unwrap();
        assert_eq!(sent.body["messages"][1]["content"][0]["type"], "text");
    }

    #[tokio::test]
    async fn starts_a_branch_as_the_original_was_sent() {
        let fake = FakeApi::start().await;
        let (state, _dir) = state(&fake.url);
        fake.set_key(&state, "sk-ant-good").await;
        fake.answer(Answer::stream(&calls_a_tool("toolu_1")));
        post(&state, conversation(json!(first_turn()))).await;
        fake.answer(Answer::stream(&says_done()));
        post(&state, conversation(json!(second_turn()))).await;
        let original = fake.requests().pop().unwrap().body;

        let mut messages = second_turn();
        messages.push(json!({"role": "assistant", "content": [{"type": "text", "text": "Done."}]}));
        messages.push(json!({"role": "user", "content": [{"type": "text", "text": "An aside"}]}));
        let mut branch = conversation(json!(messages));
        branch["effort"] = json!("low");
        branch["branch_of"] = json!("agent-session-7");
        // Also a one-off, without a session of its own.
        for session in [json!("branch-of-7"), Value::Null] {
            branch["session"] = session;
            fake.answer(Answer::stream(&says_done()));
            post(&state, branch.clone()).await;
            let sent = fake.requests().pop().unwrap().body;
            // Everything the original's request cached comes first, the thinking included.
            assert_eq!(sent["system"], original["system"]);
            assert_eq!(sent["tools"], original["tools"]);
            assert_eq!(sent["cache_control"], original["cache_control"]);
            let common = original["messages"].as_array().unwrap();
            assert_eq!(common[1]["content"][0]["type"], "thinking");
            assert!(sent["messages"].as_array().unwrap().starts_with(common));
        }
    }

    #[tokio::test]
    async fn sends_again_without_thinking_the_api_refuses() {
        let fake = FakeApi::start().await;
        let (state, _dir) = state(&fake.url);
        fake.set_key(&state, "sk-ant-good").await;
        fake.answer(Answer::stream(&calls_a_tool("toolu_1")));
        post(&state, conversation(json!(first_turn()))).await;

        // The system prompt changed since: the API refuses the thinking.
        let mut changed = conversation(json!(second_turn()));
        changed["system"] = json!("Be very brief.");
        fake.answer(Answer::error(400, "invalid_request_error", "messages.1.content.0: Invalid `signature` in `thinking` block: The block is bound to a different conversation."));
        fake.answer(Answer::stream(&says_done()));
        let (_, events, _) = post(&state, changed.clone()).await;
        assert_eq!(
            events.last(),
            Some(&Event::Stop {
                reason: StopReason::EndTurn
            })
        );
        let mut requests = fake.requests();
        let again = requests.pop().unwrap();
        let first = requests.pop().unwrap();
        assert_eq!(first.body["messages"][1]["content"][0]["type"], "thinking");
        assert_eq!(again.body["messages"][1]["content"][0]["type"], "text");

        // It's forgotten: the next request doesn't try it again.
        fake.answer(Answer::stream(&says_done()));
        post(&state, changed).await;
        let sent = fake.requests().pop().unwrap();
        assert_eq!(sent.body["messages"][1]["content"][0]["type"], "text");

        // A refusal without thinking to drop is passed on, as not worth trying again.
        fake.answer(Answer::error(400, "invalid_request_error", "messages: bad"));
        let (_, events, _) = post(&state, conversation(json!(first_turn()))).await;
        assert_eq!(
            events,
            [Event::error(
                "the Anthropic API answered 400 Bad Request: messages: bad",
                false
            )]
        );
    }

    #[tokio::test]
    async fn passes_the_apis_errors_on() {
        let fake = FakeApi::start().await;
        let (state, _dir) = state(&fake.url);
        fake.set_key(&state, "sk-ant-good").await;
        let error = |answer: Answer| {
            fake.answer(answer);
            let state = state.clone();
            async move {
                let (status, events, _) = post(&state, conversation(json!(first_turn()))).await;
                assert_eq!(status, StatusCode::OK);
                assert_eq!(events.len(), 1, "{events:?}");
                events.into_iter().next().unwrap()
            }
        };

        let event = error(Answer::error(
            401,
            "authentication_error",
            "invalid x-api-key",
        ))
        .await;
        assert!(matches!(
            event,
            Event::Error {
                retryable: false,
                kind: None,
                ..
            }
        ));
        let event = error(Answer::error(529, "overloaded_error", "Overloaded")).await;
        assert!(matches!(
            event,
            Event::Error {
                retryable: true,
                ..
            }
        ));
        let event = error(Answer::error(429, "rate_limit_error", "slow down")).await;
        assert!(matches!(
            event,
            Event::Error {
                retryable: true,
                kind: None,
                ..
            }
        ));
        let event = error(Answer::error(
            400,
            "invalid_request_error",
            "You have reached your specified API usage limits. You will regain access on 2027-01-01 at 00:00 UTC.",
        ))
        .await;
        assert!(matches!(
            event,
            Event::Error {
                kind: Some(ErrorKind::UsageLimit),
                retryable: false,
                resets_at: None,
                ..
            }
        ));
        // In the stream, after some of the answer: what came is kept, then the error.
        let broken = [
            api_event(json!({"type": "message_start", "message": {"usage": {}}})),
            api_event(json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": "Par"}})),
            api_event(json!({"type": "error", "error": {"type": "overloaded_error", "message": "Overloaded"}})),
        ]
        .concat();
        fake.answer(Answer::stream(&broken));
        let (_, events, _) = post(&state, conversation(json!(first_turn()))).await;
        assert_eq!(
            events,
            [
                Event::Text { text: "Par".into() },
                Event::error("the Anthropic API failed: Overloaded", true)
            ]
        );
        // A stream that ends before the answer did.
        fake.answer(Answer::stream(
            &broken[..broken.find("event: error").unwrap()],
        ));
        let (_, events, _) = post(&state, conversation(json!(first_turn()))).await;
        assert_eq!(
            events.last(),
            Some(&Event::error(
                "the Anthropic API's answer ended early",
                true
            ))
        );

        // A request that can't be answered at all is refused before the API is asked.
        let before = fake.requests().len();
        let mut unknown = conversation(json!(first_turn()));
        unknown["model"] = json!("claude-unknown");
        let (status, _, body) = post(&state, unknown).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(body["error"].as_str().unwrap().contains("unknown model"));
        assert_eq!(fake.requests().len(), before);
    }

    #[tokio::test]
    async fn stops_the_api_request_when_the_caller_leaves() {
        let fake = FakeApi::start().await;
        let (state, _dir) = state(&fake.url);
        fake.set_key(&state, "sk-ant-good").await;
        let start = [
            api_event(json!({"type": "message_start", "message": {"usage": {}}})),
            api_event(json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": "Hel"}})),
        ]
        .concat();
        let closed = fake.answer(Answer::stream(&start).held());

        let request = axum::http::Request::post(MESSAGES_PATH)
            .header("content-type", "application/json")
            .body(Body::from(conversation(json!(first_turn())).to_string()))
            .unwrap();
        let response = router().with_state(state).oneshot(request).await.unwrap();
        let mut body = response.into_body().into_data_stream();
        let first = body.next().await.unwrap().unwrap();
        assert!(String::from_utf8_lossy(&first).contains("Hel"));
        drop(body);
        tokio::time::timeout(Duration::from_secs(5), closed.notified())
            .await
            .expect("the API's response was dropped");
    }

    /// Requests of about `size` bytes, an image's worth of base64 for a model that doesn't
    /// exist: 400 when the body was read, 413 when it was too big to.
    async fn status_for_body_of(state: &AppState, size: usize) -> StatusCode {
        let image = json!({"type": "image", "media_type": "image/png", "data": "A".repeat(size)});
        let body = json!({"model": "none", "messages": [{"role": "user", "content": [image]}]});
        post(state, body).await.0
    }

    #[tokio::test]
    async fn takes_requests_with_several_images() {
        let (state, _dir) = state("http://127.0.0.1:9");
        assert_eq!(
            status_for_body_of(&state, 10 * 1024 * 1024).await,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            status_for_body_of(&state, MAX_BODY_BYTES).await,
            StatusCode::PAYLOAD_TOO_LARGE
        );
    }
}
