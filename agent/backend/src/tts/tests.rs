use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use serde_json::{Value, json};
use tower::ServiceExt;

use super::*;
use crate::automations::tests::Agent;

async fn say(agent: &Agent, body: Value) -> (StatusCode, String) {
    let request = Request::post("/api/voice/speak")
        .header("x-brxsys-user", "1")
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let response = agent.router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, String::from_utf8(body.into()).unwrap())
}

/// Each language has a voice of its own, one that's offered now and speaks it, for each user.
#[tokio::test]
async fn chooses_voices() {
    let agent = Agent::new().await;
    let (code, offered) = agent.call("GET", "/voice/voices", Some(1), None).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(offered.as_array().unwrap().len(), 1, "without the one that doesn't answer");
    assert_eq!((&offered[0]["id"], &offered[0]["name"]), (&json!("speaks"), &json!("Speaks")));

    let patch = async |voices: Value| {
        let body = json!({ "voices": voices });
        agent.call("PATCH", "/voice/preferences", Some(1), Some(body)).await
    };
    let voice = |provider: &str, voice: &str| json!({ "provider": provider, "voice": voice });
    let anna = voice("speaks", "anna");
    let (code, now) = patch(json!({ "hu": anna })).await;
    assert_eq!((code, &now["voices"]), (StatusCode::OK, &json!({ "hu": anna, "en": null })));
    let amy = voice("speaks", "amy");
    let (_, now) = patch(json!({ "en": amy })).await;
    assert_eq!(now["voices"], json!({ "hu": anna, "en": amy }), "the other stays");

    for (bad, why) in [
        (json!({ "en": anna }), "Anna doesn't speak en"),
        (json!({ "hu": null, "en": voice("speaks", "x") }), "there's no voice x"),
        (json!({ "hu": voice("mute", "anna") }), "of a provider mute"),
        (json!({ "xx": null }), "invalid language"),
    ] {
        let (code, answer) = patch(bad).await;
        assert_eq!(code, StatusCode::BAD_REQUEST);
        assert!(answer["error"].as_str().unwrap().contains(why), "{answer}");
    }
    let (_, now) = patch(json!({ "en": null })).await;
    assert_eq!(now["voices"], json!({ "hu": anna, "en": null }));
    let (_, other) = agent.call("GET", "/voice/preferences", Some(2), None).await;
    assert_eq!(other["voices"], json!({ "hu": null, "en": null }));
    let (code, _) = agent.call("GET", "/voice/voices", None, None).await;
    assert!(code.is_client_error(), "for signed-in users");
}

/// The chosen voice speaks, or it's said why it can't: no other does instead.
#[tokio::test]
async fn speaks_with_the_chosen_voice() {
    let agent = Agent::new().await;
    let choose = async |provider: &str, voice: &str| {
        sqlx::query("INSERT OR REPLACE INTO voice_choices VALUES (1, 'hu', ?, ?)")
            .bind(provider)
            .bind(voice)
            .execute(&agent.db)
            .await
            .unwrap();
    };
    let hu = json!({ "language": "hu", "text": "Szia!" });
    let (code, why) = say(&agent, hu.clone()).await;
    assert_eq!(code, StatusCode::CONFLICT);
    assert!(why.contains("the browser's voice"), "{why}");

    choose("speaks", "anna").await;
    let spoken = say(&agent, hu.clone()).await;
    assert_eq!(spoken, (StatusCode::OK, r#""anna" says "Szia!""#.into()));
    let (code, _) = say(&agent, json!({ "language": "en", "text": "Hi!" })).await;
    assert_eq!(code, StatusCode::CONFLICT, "that's the browser's");
    for text in [" ".to_owned(), "?!…\u{a0}\u{200b}".to_owned(), "x".repeat(MAX_TEXT_CHARS + 1)] {
        let (code, _) = say(&agent, json!({ "language": "hu", "text": text })).await;
        assert_eq!(code, StatusCode::BAD_REQUEST);
    }

    choose("speaks", "gone").await;
    let (code, why) = say(&agent, hu.clone()).await;
    assert_eq!(code, StatusCode::CONFLICT);
    assert!(why.contains("The voice gone of speaks can't speak now: unknown voice"), "{why}");
    choose("mute", "anna").await;
    let (code, why) = say(&agent, hu).await;
    assert_eq!(code, StatusCode::CONFLICT);
    assert!(why.contains("mute isn't there"), "{why}");
}
