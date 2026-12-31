use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use tower::ServiceExt;

use super::*;
use crate::automations::tests::Agent;

/// So many seconds of a tone.
pub fn tone(seconds: usize, loud: i16) -> Vec<u8> {
    let samples = seconds * SAMPLE_RATE as usize;
    (0..samples).flat_map(|at| if at % 80 < 40 { loud } else { -loud }.to_le_bytes()).collect()
}

async fn call(agent: &Agent, method: &str, user: i64, body: Vec<u8>) -> (StatusCode, Vec<u8>) {
    let request = Request::builder()
        .method(method)
        .uri("/api/voice/own")
        .header("x-brxsys-user", user.to_string())
        .body(Body::from(body))
        .unwrap();
    let response = agent.router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    (status, to_bytes(response.into_body(), usize::MAX).await.unwrap().into())
}

async fn is_known(agent: &Agent, user: i64) -> bool {
    let (_, preferences) = agent.call("GET", "/voice/preferences", Some(user), None).await;
    preferences["own_voice"].as_bool().unwrap()
}

/// Each user has their own recording, can hear it, and nothing of it is left once it's deleted.
#[tokio::test]
async fn keeps_a_recording_until_its_deleted() {
    let agent = Agent::new().await;
    assert_eq!(call(&agent, "GET", 1, vec![]).await.0, StatusCode::NOT_FOUND);
    assert!(!is_known(&agent, 1).await);
    for seconds in [15, 6] {
        let (code, kept) = call(&agent, "PUT", 1, tone(seconds, 3000)).await;
        assert_eq!(code, StatusCode::OK);
        assert_eq!(String::from_utf8(kept).unwrap(), format!("{{\"seconds\":{seconds}.0}}"));
        let (code, file) = call(&agent, "GET", 1, vec![]).await;
        assert_eq!((code, &file[..4], &file[44..]), (StatusCode::OK, &b"RIFF"[..], &tone(seconds, 3000)[..]));
    }
    assert!(is_known(&agent, 1).await && !is_known(&agent, 2).await);
    assert_eq!(call(&agent, "GET", 2, vec![]).await.0, StatusCode::NOT_FOUND);

    let dir = path(&agent.db, User(1)).parent().unwrap().to_owned();
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    assert_eq!(call(&agent, "DELETE", 2, vec![]).await.0, StatusCode::NO_CONTENT);
    assert!(is_known(&agent, 1).await, "another user's stays");
    assert_eq!(call(&agent, "DELETE", 1, vec![]).await.0, StatusCode::NO_CONTENT);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    assert!(!is_known(&agent, 1).await);
}

/// What can't be a voice is refused, and the recording before it stays.
#[tokio::test]
async fn refuses_what_is_no_voice() {
    let agent = Agent::new().await;
    call(&agent, "PUT", 1, tone(5, 3000)).await;
    let mut odd = tone(6, 3000);
    odd.pop();
    for (bad, why) in [
        (tone(4, 3000), "5 to 20 seconds"),
        (tone(21, 3000), "5 to 20 seconds"),
        (tone(60, 3000), "5 to 20 seconds"),
        (odd, "whole 16-bit samples"),
        (tone(10, 20), "nothing can be heard"),
    ] {
        let (code, error) = call(&agent, "PUT", 1, bad).await;
        let error = String::from_utf8(error).unwrap();
        assert!(code == StatusCode::BAD_REQUEST && error.contains(why), "{code} {error}");
    }
    assert_eq!(load(&agent.db, User(1)).await.unwrap().unwrap(), tone(5, 3000));
}
