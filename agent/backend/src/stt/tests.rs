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

/// The setting says where the audio goes, so a change ends the listening that goes on.
#[tokio::test]
async fn a_changed_setting_ends_the_listening() {
    let agent = Agent::new().await;
    let url = serve(&agent).await;
    let clear = json!({ "speech_to_text": null });
    let other = json!({ "max_subagents": 5 });
    choose(&agent, "hears", "counts").await;
    let mut page = open(&url).await;
    assert_eq!(next(&mut page).await.unwrap(), json!({ "type": "ready" }));
    // Another setting doesn't matter.
    agent.call("PATCH", "/settings", Some(1), Some(other)).await;
    let waited = timeout(CHECK_CHOICE * 2, page.next()).await;
    assert!(waited.is_err(), "{waited:?}");
    agent.call("PATCH", "/settings", Some(1), Some(clear)).await;
    let event = next(&mut page).await.unwrap();
    assert_eq!((&event["type"], &event["code"]), (&json!("error"), &json!("not_ready")));
    assert!(event["message"].as_str().unwrap().contains("choose something else"), "{event}");
    assert_eq!(next(&mut page).await, None);
}

/// A message that's too large is refused with an error, not with a lost connection.
#[tokio::test]
async fn refuses_large_messages() {
    let agent = Agent::new().await;
    choose(&agent, "hears", "counts").await;
    let mut page = open(&serve(&agent).await).await;
    assert_eq!(next(&mut page).await.unwrap(), json!({ "type": "ready" }));
    let audio = vec![0; MAX_AUDIO_BYTES + 2];
    page.send(tungstenite::Message::binary(audio)).await.unwrap();
    assert_eq!(next(&mut page).await.unwrap()["code"], "bad_request");
    assert_eq!(next(&mut page).await, None);

    // Also one that's too large to be read, while it's still being sent.
    let (mut sending, mut events) = open(&serve(&agent).await).await.split();
    let huge = tungstenite::Message::binary(vec![0; 6_000_000]);
    let sent = tokio::spawn(async move { sending.send(huge).await });
    let error = async {
        loop {
            let message = events.next().await.unwrap().unwrap();
            if message.to_text().unwrap().contains("bad_request") {
                return;
            }
        }
    };
    timeout(Duration::from_secs(4), error).await.expect("it wasn't told why");
    sent.abort();
}

/// A user with a recorded voice is listened to alone, by a model that can, unless the page wants
/// everyone.
#[tokio::test]
async fn listens_to_the_recorded_voice() {
    let agent = Agent::new().await;
    let url = serve(&agent).await;
    let everyone = format!("{url}?everyone=true");
    let ready = async |url: &str| {
        let mut page = open(url).await;
        let ready = next(&mut page).await.unwrap();
        (page, ready)
    };
    let plain = json!({ "type": "ready" });
    choose(&agent, "hears", "knows").await;
    assert_eq!(ready(&url).await.1, plain, "nothing was recorded");

    let file = agent.db.connect_options().get_filename().with_file_name("voices").join("1.pcm");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, [1; 3_000]).unwrap();
    let (mut page, told) = ready(&url).await;
    assert_eq!(told, json!({ "type": "ready", "one_voice": true, "sample": 4_000 }));
    let expect = async |page: &mut Page| {
        let expect = r#"{"type":"expect","ms":9000}"#;
        page.send(tungstenite::Message::text(expect)).await.unwrap();
        page.send(tungstenite::Message::binary(vec![0; 2])).await.unwrap();
        next(page).await.unwrap()["text"].clone()
    };
    assert_eq!(expect(&mut page).await, "expects");
    let (mut unfiltered, told) = ready(&everyone).await;
    assert_eq!(told, plain);
    assert_eq!(expect(&mut unfiltered).await, "2 bytes for knows in hu", "it may not know the request");
    choose(&agent, "hears", "counts").await;
    assert_eq!(ready(&url).await.1, plain, "it can't");

    // Deleted, the connection that has it ends, and the page starts another.
    choose(&agent, "hears", "knows").await;
    let (mut page, _) = ready(&url).await;
    std::fs::remove_file(&file).unwrap();
    let event = next(&mut page).await.unwrap();
    assert_eq!((&event["type"], &event["code"]), (&json!("error"), &json!("voice_changed")));
    assert_eq!(next(&mut page).await, None);
    assert_eq!(ready(&url).await.1, plain);
}
