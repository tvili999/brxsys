use axum::http::StatusCode;
use brxsys_stt_provider_api::SAMPLE_RATE;
use serde_json::{Value, json};

use super::*;
use crate::automations::tests::Agent;

type Page = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// The agent on a port of its own, as WebSockets need a real connection.
async fn serve(agent: &Agent) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}/api/voice/listen", listener.local_addr().unwrap());
    let router = agent.router.clone();
    tokio::spawn(async move { axum::serve(listener, router).await });
    url
}

async fn open(url: &str) -> Page {
    let mut request = url.into_client_request().unwrap();
    request.headers_mut().insert("x-brxsys-user", "1".parse().unwrap());
    let (mut page, _) = connect_async(request).await.unwrap();
    // The model a page names doesn't count.
    let start = json!({ "type": "start", "model": "other", "language": "hu" });
    page.send(tungstenite::Message::text(start.to_string())).await.unwrap();
    page
}

async fn next(page: &mut Page) -> Option<Value> {
    let message = timeout(Duration::from_secs(10), page.next()).await.expect("nothing came");
    match message {
        Some(Ok(tungstenite::Message::Text(text))) => Some(serde_json::from_str(&text).unwrap()),
        Some(Ok(tungstenite::Message::Close(_))) | None => None,
        other => panic!("{other:?}"),
    }
}

async fn choose(agent: &Agent, provider: &str, model: &str) {
    sqlx::query("UPDATE settings SET stt_provider = ?, stt_model = ? WHERE id = 1")
        .bind(provider)
        .bind(model)
        .execute(&agent.db)
        .await
        .unwrap();
}

/// The settings take a model that's offered now, and the panel is told what it can do, or why it
/// can't listen: it's never replaced.
#[tokio::test]
async fn chooses_a_recognizer() {
    let agent = Agent::new().await;
    let get = async |path| agent.call("GET", path, Some(1), None).await;
    let patch = async |value: Value| {
        let body = json!({ "speech_to_text": value });
        agent.call("PATCH", "/settings", Some(1), Some(body)).await
    };
    assert_eq!(get("/settings").await.1["speech_to_text"], Value::Null);
    assert_eq!(get("/voice/recognizer").await, (StatusCode::OK, Value::Null));

    let (code, offered) = get("/voice/recognizers").await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(offered.as_array().unwrap().len(), 1, "without the one that doesn't answer");
    assert_eq!((&offered[0]["id"], &offered[0]["name"]), (&json!("hears"), &json!("Hears")));
    assert_eq!(offered[0]["models"][0]["languages"], json!(["en", "hu"]));

    let choice = json!({ "provider": "hears", "model": "counts" });
    let (code, settings) = patch(choice.clone()).await;
    assert_eq!((code, &settings["speech_to_text"]), (StatusCode::OK, &choice));
    let (_, chosen) = get("/voice/recognizer").await;
    assert_eq!((&chosen["provider"], &chosen["model"]), (&json!("hears"), &json!("counts")));
    assert_eq!((&chosen["ready"]["name"], &chosen["problem"]), (&json!("Counts"), &Value::Null));

    for (bad, why) in [
        (json!({ "provider": "deaf", "model": "counts" }), "there's no speech-to-text provider deaf"),
        (json!({ "provider": "hears", "model": "x" }), "Hears has no model x; its models are: counts"),
        (json!({ "provider": "hears" }), "must be null or an object"),
        (json!("hears"), "must be null or an object"),
    ] {
        let (code, answer) = patch(bad).await;
        assert_eq!(code, StatusCode::BAD_REQUEST);
        assert!(answer["error"].as_str().unwrap().contains(why), "{answer}");
    }
    assert_eq!(get("/settings").await.1["speech_to_text"], choice, "unchanged");

    choose(&agent, "hears", "removed").await;
    let (_, chosen) = get("/voice/recognizer").await;
    assert_eq!(chosen["ready"], Value::Null);
    assert_eq!(chosen["problem"], "Hears doesn't have the speech model removed now.");
    choose(&agent, "deaf", "counts").await;
    let (_, chosen) = get("/voice/recognizer").await;
    assert!(chosen["problem"].as_str().unwrap().contains("deaf isn't there"), "{chosen}");

    let (code, settings) = patch(Value::Null).await;
    assert_eq!((code, &settings["speech_to_text"]), (StatusCode::OK, &Value::Null));

    for path in ["/voice/recognizers", "/voice/recognizer", "/voice/listen"] {
        let (code, _) = agent.call("GET", path, None, None).await;
        assert!(code.is_client_error(), "{path} is for signed-in users: {code}");
    }
}

/// The audio goes to the chosen model, with the package's token, and its events come back.
#[tokio::test]
async fn passes_the_audio_on() {
    let agent = Agent::new().await;
    choose(&agent, "hears", "counts").await;
    let url = serve(&agent).await;
    let mut page = open(&url).await;
    assert_eq!(next(&mut page).await.unwrap(), json!({ "type": "ready" }));
    let second = vec![0; 2 * SAMPLE_RATE as usize];
    page.send(tungstenite::Message::binary(second)).await.unwrap();
    let phrase = next(&mut page).await.unwrap();
    assert_eq!(phrase["text"], "32000 bytes for counts in hu");
    // What comes after the stop still arrives, and then it's over without an error.
    page.send(tungstenite::Message::text(r#"{"type":"stop"}"#)).await.unwrap();
    assert_eq!(next(&mut page).await.unwrap()["text"], "the last");
    assert_eq!(next(&mut page).await, None);
}

/// Whatever goes wrong is told, and nothing else listens instead.
#[tokio::test]
async fn tells_why_it_stopped() {
    let agent = Agent::new().await;
    let url = serve(&agent).await;
    let failed = async || {
        let mut page = open(&url).await;
        let mut event = next(&mut page).await.unwrap();
        if event["type"] == "ready" {
            event = next(&mut page).await.unwrap();
        }
        assert_eq!(event["type"], "error", "{event}");
        assert_eq!(next(&mut page).await, None);
        event["message"].as_str().unwrap().to_owned()
    };
    assert!(failed().await.contains("leave speech recognition to the browser"));
    choose(&agent, "deaf", "counts").await;
    assert!(failed().await.contains("deaf isn't there"));
    // The provider's own error is the only one.
    choose(&agent, "hears", "refuses").await;
    assert_eq!(failed().await, "there's no model refuses");
    choose(&agent, "hears", "breaks").await;
    assert!(failed().await.contains("provider hears was lost"));
}
