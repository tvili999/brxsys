use super::{
    control::{state, switched_on},
    *,
};

#[tokio::test]
async fn the_page_is_served() {
    let client = Client::new();
    for (path, kind) in [
        ("/", "text/html; charset=utf-8"),
        ("/page.css", "text/css"),
        ("/page.js", "text/javascript"),
    ] {
        let answer = client.get(path).await;
        assert_eq!(answer.headers[header::CONTENT_TYPE], kind);
    }
}

#[tokio::test]
async fn it_shows_the_requests_with_the_newest_first() {
    let client = Client::new();
    let code = client.code_for("alice").await;
    client
        .exchange_as("brxsys:a-wrong-secret", &token_parameters(&code))
        .await;
    client.get("/application/o/brxsys/jwks").await;

    let state = state(&client).await;
    let [unknown, exchange, login] = state["requests"].as_array().unwrap().as_slice() else {
        panic!("{state}");
    };
    assert_eq!(unknown["address"], "/application/o/brxsys/jwks");
    assert_eq!(unknown["status"], 404);
    assert_eq!(exchange["method"], "POST");
    assert_eq!(exchange["client"], "brxsys");
    assert_eq!(exchange["status"], 400);
    let problem = exchange["problem"].as_str().unwrap();
    assert!(problem.contains("invalid_client"));
    assert!(exchange["body"].as_str().unwrap().contains(&code));
    assert!(!state.to_string().contains("a-wrong-secret"));
    assert_eq!(login["body"], "person=alice");
    assert_eq!(login["status"], 303);
}

#[tokio::test(start_paused = true)]
async fn it_shows_a_request_that_is_not_answered() {
    let client = Client::new();
    client.switch_on("no_answer").await;
    let asked = client.get("/application/o/brxsys/jwks/");
    let _ = tokio::time::timeout(std::time::Duration::from_secs(1), asked).await;
    let requests = &state(&client).await["requests"];
    assert_eq!(requests[0]["address"], "/application/o/brxsys/jwks/");
    assert!(requests[0]["status"].is_null());
}

#[tokio::test]
async fn only_the_newest_requests_are_kept() {
    let client = Client::new();
    for number in 1..=201 {
        client.get(&format!("/application/{number}")).await;
    }
    let state = state(&client).await;
    let requests = state["requests"].as_array().unwrap();
    assert_eq!(requests.len(), 200);
    assert_eq!(requests[0]["address"], "/application/201");
    assert_eq!(requests[199]["address"], "/application/2");
}

#[tokio::test]
async fn a_reset_forgets_the_requests_and_turns_the_failures_off() {
    let client = Client::new();
    client.switch_on("server_error").await;
    client.get("/application/o/brxsys/jwks/").await;
    client.control("POST", "/mock/reset").await;
    let state = state(&client).await;
    assert_eq!(state["requests"].as_array().unwrap().len(), 0);
    assert!(switched_on(&state).is_empty());
}
