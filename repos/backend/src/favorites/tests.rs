use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header::CONTENT_TYPE},
};
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;

use super::{Favorite, Store};

const ANNA: &str = "1";
const BEN: &str = "2";

struct World {
    app: Router,
    dir: TempDir,
}

fn address(name: &str) -> String {
    format!("https://git.example.com/example/{name}")
}

impl World {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.unwrap();
        Self {
            app: crate::app(store, None),
            dir,
        }
    }

    async fn send(
        &self,
        user: Option<&str>,
        method: Method,
        path: &str,
        body: Value,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method(method)
            .uri(format!("/api/favorites{path}"))
            .header(CONTENT_TYPE, "application/json");
        if let Some(user) = user {
            request = request.header("x-brxsys-user", user);
        }
        let request = request.body(Body::from(body.to_string())).unwrap();
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap_or_default())
    }

    async fn add(&self, user: &str, name: &str) -> Favorite {
        let body = json!({ "address": address(name), "name": name, "group": "example" });
        let (status, added) = self.send(Some(user), Method::PUT, "", body).await;
        assert_eq!(status, StatusCode::OK, "{added}");
        serde_json::from_value(added).unwrap()
    }

    async fn remove(&self, user: &str, name: &str) {
        let path = format!("?address={}", address(name));
        let (status, _) = self
            .send(Some(user), Method::DELETE, &path, Value::Null)
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }

    async fn follow(&self, user: &str, from: &str, to: &str) -> StatusCode {
        let body = json!({
            "from": address(from), "address": address(to), "name": to, "group": "example",
        });
        self.send(Some(user), Method::PUT, "/known", body).await.0
    }

    async fn names(&self, user: &str) -> Vec<String> {
        let (_, all) = self.send(Some(user), Method::GET, "", Value::Null).await;
        let all: Vec<Favorite> = serde_json::from_value(all).unwrap();
        for favorite in &all {
            assert_eq!(favorite.address, address(&favorite.name));
        }
        all.into_iter().map(|favorite| favorite.name).collect()
    }
}

#[tokio::test]
async fn each_user_has_their_own_in_the_order_they_were_added() {
    let world = World::new().await;
    for name in ["shop", "api", "board"] {
        world.add(ANNA, name).await;
    }
    world.add(BEN, "api").await;
    world.add(ANNA, "shop").await;
    assert_eq!(world.names(ANNA).await, ["shop", "api", "board"]);
    world.remove(ANNA, "api").await;
    world.remove(ANNA, "api").await;
    assert_eq!(world.names(ANNA).await, ["shop", "board"]);
    assert_eq!(world.names(BEN).await, ["api"]);

    let again = Store::open(world.dir.path()).await.unwrap();
    assert_eq!(again.list(1).await.unwrap().len(), 2);
}

#[tokio::test]
async fn one_that_was_removed_by_mistake_gets_its_place_back() {
    let world = World::new().await;
    let shop = world.add(ANNA, "shop").await;
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    world.add(ANNA, "api").await;
    world.remove(ANNA, "shop").await;
    let (status, back) = world.send(Some(ANNA), Method::PUT, "", json!(shop)).await;
    assert_eq!((status, back), (StatusCode::OK, json!(shop)));
    assert_eq!(world.names(ANNA).await, ["shop", "api"]);

    let later = json!({ "added_at": i64::MAX, "address": address("x"), "name": "x", "group": "" });
    let (_, added) = world.send(Some(ANNA), Method::PUT, "", later).await;
    assert!(added["added_at"].as_i64().unwrap() < i64::MAX);
}

#[tokio::test]
async fn a_renamed_project_is_followed_and_isnt_there_twice() {
    let world = World::new().await;
    for name in ["shop", "api", "store"] {
        world.add(ANNA, name).await;
        world.add(BEN, name).await;
    }
    assert_eq!(world.follow(ANNA, "api", "service").await, StatusCode::OK);
    assert_eq!(world.names(ANNA).await, ["shop", "service", "store"]);
    assert_eq!(world.follow(ANNA, "shop", "store").await, StatusCode::OK);
    assert_eq!(world.names(ANNA).await, ["store", "service"]);
    assert_eq!(world.names(BEN).await, ["shop", "api", "store"]);
}

#[tokio::test]
async fn following_doesnt_bring_back_one_that_was_removed() {
    let world = World::new().await;
    world.add(ANNA, "shop").await;
    world.remove(ANNA, "shop").await;
    let status = world.follow(ANNA, "shop", "store").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(world.names(ANNA).await.is_empty());
}

#[tokio::test]
async fn refuses_nobody_and_nonsense() {
    let world = World::new().await;
    let good = json!({ "address": address("shop"), "name": "shop", "group": "" });
    for (method, path) in [
        (Method::GET, ""),
        (Method::PUT, ""),
        (Method::PUT, "/known"),
        (Method::DELETE, "?address=https://git.example.com/a/b"),
    ] {
        let (status, _) = world.send(None, method, path, good.clone()).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{path}");
    }
    for (field, value) in [
        ("address", "javascript:alert(1)".to_owned()),
        ("name", " ".to_owned()),
        ("name", "a".repeat(1001)),
        ("group", "a".repeat(1001)),
    ] {
        let mut wrong = good.clone();
        wrong[field] = value.into();
        let (status, answer) = world.send(Some(ANNA), Method::PUT, "", wrong).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{field}");
        assert!(answer["error"].is_string());
    }
    assert!(world.names(ANNA).await.is_empty());
}
