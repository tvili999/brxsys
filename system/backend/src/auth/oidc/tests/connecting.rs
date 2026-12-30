use super::*;
use crate::auth::{api_tokens, package_tokens};

async fn connection_of(world: &World, username: &str) -> Value {
    let token = world.token_of(username).await;
    let answer = world.call("GET", "/account", &token).await;
    assert_eq!(answer.status, StatusCode::OK);
    assert_eq!(answer.body["username"], username);
    answer.body["connection"].clone()
}

#[tokio::test]
async fn the_account_shows_what_is_connected() {
    let mut world = World::new().await;
    assert_eq!(connection_of(&world, "admin").await, Value::Null);
    world.connect_admin().await;

    let connection = connection_of(&world, "admin").await;
    assert_eq!(connection["account_name"], "alice");
    assert_eq!(connection["disconnect_lock"], Value::Null);
    assert!(connection["connected_at"].as_str().unwrap().ends_with('Z'));
    assert_eq!(connection_of(&world, "bob").await, Value::Null);

    world.restart_with(None);
    let token = world.token_of("admin").await;
    let account = world.call("GET", "/account", &token).await.body;
    assert_eq!(
        account,
        json!({
            "username": "admin",
            "provider": null,
            "connection": null,
            "password_login_off_waits_for": null
        })
    );
}

#[tokio::test]
async fn an_account_of_another_user_is_not_connected() {
    let world = World::new().await;
    world.connect_admin().await;
    let bob = world.token_of("bob").await;
    let answer = world.connect(&bob, "alice").await;
    assert_eq!(answer.status, StatusCode::CONFLICT);
    assert_eq!(answer.failure(), "belongs_to_another_user");
    assert_eq!(world.log_in("alice").await.username(), "admin");
}

#[tokio::test]
async fn a_user_has_one_account_at_the_provider() {
    let world = World::new().await;
    world.connect_admin().await;
    let admin = world.token_of("admin").await;
    let same_again = world.connect(&admin, "alice").await;
    assert_eq!(same_again.body["outcome"], "connected");
    let another = world.connect(&admin, "ben").await;
    assert_eq!(another.failure(), "other_account_connected");
    assert_eq!(
        connection_of(&world, "admin").await["account_name"],
        "alice"
    );
}

#[tokio::test]
async fn an_account_outside_the_group_is_not_connected() {
    let world = World::new().await;
    let admin = world.token_of("admin").await;
    let answer = world.connect(&admin, "cara").await;
    assert_eq!(answer.failure(), "not_in_group");
    assert_eq!(connection_of(&world, "admin").await, Value::Null);
}

#[tokio::test]
async fn connecting_is_finished_by_the_user_who_started_it() {
    let world = World::new().await;
    let admin = world.token_of("admin").await;
    let bob = world.token_of("bob").await;
    let started = world.call("POST", "/oidc/connect", &admin).await;
    let returned = world.choose("alice", &started).await;
    for token in [None, Some(bob.as_str()), Some("invalid")] {
        assert_eq!(world.finish(&returned, token).await.failure(), "expired");
    }
    let finished = world.finish(&returned, Some(&admin)).await;
    assert_eq!(finished.body["outcome"], "connected");
}

#[tokio::test]
async fn a_disconnected_account_no_longer_logs_in_as_the_user() {
    let world = World::new().await;
    world.connect_admin().await;
    let admin = world.token_of("admin").await;
    let gone = world.call("DELETE", "/account/connection", &admin).await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
    assert_eq!(connection_of(&world, "admin").await, Value::Null);
    assert_eq!(world.log_in("alice").await.failure(), "admin_not_connected");

    let again = world.call("DELETE", "/account/connection", &admin).await;
    assert_eq!(again.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_user_without_a_password_stays_connected() {
    let world = World::new().await;
    world.connect_admin().await;
    world.log_in("ben").await;
    assert_eq!(
        connection_of(&world, "ben").await["disconnect_lock"],
        "no_password"
    );
    let ben = world.token_of("ben").await;
    let refused = world.call("DELETE", "/account/connection", &ben).await;
    assert_eq!(refused.status, StatusCode::CONFLICT);

    users::upsert(&world.db, "ben", "hash").await.unwrap();
    let gone = world.call("DELETE", "/account/connection", &ben).await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn only_a_person_in_the_shell_connects_and_disconnects() {
    let world = World::new().await;
    let admin = world.user("admin").await;
    let started = world
        .call("POST", "/oidc/connect", &world.token_of("admin").await)
        .await;
    let returned = world.choose("alice", &started).await;

    let api_token = api_tokens::issue(&world.db, admin.id, "script").await;
    let page = world.jwt.issue_scoped(admin.id, "admin", "demo");
    for token in [
        api_token.unwrap().token,
        package_tokens::issue(&world.db, "demo").await.unwrap(),
        page.unwrap(),
    ] {
        let connect = world.call("POST", "/oidc/connect", &token).await;
        assert_eq!(connect.status, StatusCode::FORBIDDEN);
        let finish = world.finish(&returned, Some(&token)).await;
        assert_eq!(finish.status, StatusCode::FORBIDDEN);
        let disconnect = world.call("DELETE", "/account/connection", &token).await;
        assert_eq!(disconnect.status, StatusCode::FORBIDDEN);
    }
    let nobody = world.call("POST", "/oidc/connect", "invalid").await;
    assert_eq!(nobody.status, StatusCode::UNAUTHORIZED);
    assert_eq!(connection_of(&world, "admin").await, Value::Null);
}
