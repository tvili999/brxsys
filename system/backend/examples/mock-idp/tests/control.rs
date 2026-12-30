use super::*;

pub async fn state(client: &Client) -> Value {
    client.get("/mock/state").await.json()
}

pub fn switched_on(state: &Value) -> Vec<&str> {
    let failures = state["failures"].as_array().unwrap().iter();
    failures
        .filter(|failure| failure["on"] == true)
        .map(|failure| failure["name"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn failures_are_switched_one_by_one() {
    let client = Client::new();
    client.switch_on("wrong_nonce").await;
    client.switch_on("expired_token").await;
    client.control("DELETE", "/mock/failures/wrong_nonce").await;
    assert_eq!(switched_on(&state(&client).await), ["expired_token"]);
    let unknown = client.control("PUT", "/mock/failures/unknown").await;
    assert_eq!(unknown, StatusCode::BAD_REQUEST);
}
