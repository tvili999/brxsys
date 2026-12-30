use super::*;

#[tokio::test]
async fn nobody_is_sent_to_an_unknown_address() {
    let client = Client::new();
    for (name, value) in [
        ("redirect_uri", Some("https://evil.example.com/")),
        (
            "redirect_uri",
            Some("https://brx.example.com/login/callback"),
        ),
        ("redirect_uri", None),
        ("client_id", Some("other")),
    ] {
        let parameters = changed(login_parameters(), name, value);
        let answer = client.choose("alice", &parameters).await;
        assert_eq!(answer.status, StatusCode::BAD_REQUEST);
        assert!(!answer.headers.contains_key(header::LOCATION));
    }
}

#[tokio::test]
async fn a_login_that_is_not_supported_returns_with_an_error() {
    let client = Client::new();
    for (name, value, error) in [
        ("response_type", "token", "unsupported_response_type"),
        ("code_challenge_method", "plain", "invalid_request"),
    ] {
        let parameters = changed(login_parameters(), name, Some(value));
        let answer = client.choose("alice", &parameters).await;
        assert_eq!(answer.returned("error").unwrap(), error);
        assert_eq!(answer.returned("state").unwrap(), "a state & more");
        assert_eq!(answer.returned("code"), None);
    }
}

#[tokio::test]
async fn someone_unknown_cannot_log_in() {
    let answer = Client::new().choose("mallory", &login_parameters()).await;
    assert_eq!(answer.status, StatusCode::BAD_REQUEST);
}
