use super::*;
use crate::auth::{api_tokens, password};

const PASSWORD: &str = "correct horse";

async fn world_with(password_login: PasswordLogin) -> World {
    let mut world = World::new().await;
    let hash = password::hash(PASSWORD.into()).await.unwrap();
    for username in ["admin", "bob"] {
        users::upsert(&world.db, username, &hash).await.unwrap();
    }
    restart(&mut world, password_login);
    world
}

fn restart(world: &mut World, password_login: PasswordLogin) {
    let settings = settings_for(&world.mock, Some(GROUP));
    world.restart_with_password_login(Some(settings), password_login);
}

async fn log_in_with(world: &World, username: &str, password: &str) -> Answer {
    let body = json!({ "username": username, "password": password });
    let request = Request::post("/login").header(header::CONTENT_TYPE, "application/json");
    world
        .send(request.body(body.to_string().into()).unwrap())
        .await
}

async fn is_offered(world: &World) -> bool {
    let options = world.call("GET", "/options", "").await.body;
    assert_eq!(options["provider"]["name"], "Mock");
    options["password_login"].as_bool().unwrap()
}

async fn account_of(world: &World, username: &str) -> Value {
    let token = world.token_of(username).await;
    world.call("GET", "/account", &token).await.body
}

#[tokio::test]
async fn stays_on_next_to_a_connected_admin_by_default() {
    let world = world_with(PasswordLogin::On).await;
    world.connect_admin().await;
    assert!(is_offered(&world).await);
    let admin = log_in_with(&world, "admin", PASSWORD).await;
    assert_eq!(admin.username(), "admin");
    let wrong = log_in_with(&world, "admin", "wrong").await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
    let account = account_of(&world, "admin").await;
    assert_eq!(account["password_login_off_waits_for"], Value::Null);
}

#[tokio::test]
async fn turned_off_it_still_works_until_the_admin_is_connected() {
    let world = world_with(PasswordLogin::Off).await;
    let bob = world.token_of("bob").await;
    world.connect(&bob, "ben").await;

    assert!(is_offered(&world).await);
    let admin = log_in_with(&world, "admin", PASSWORD).await;
    assert_eq!(admin.username(), "admin");
    for username in ["admin", "bob"] {
        let account = account_of(&world, username).await;
        assert_eq!(account["password_login_off_waits_for"], "admin");
    }
    let gone = world.call("DELETE", "/account/connection", &bob).await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn is_off_right_after_the_admin_connects() {
    let world = world_with(PasswordLogin::Off).await;
    world.connect_admin().await;

    assert!(!is_offered(&world).await);
    for (username, password) in [("admin", PASSWORD), ("admin", "wrong"), ("nobody", "x")] {
        let refused = log_in_with(&world, username, password).await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN);
        assert_eq!(refused.body["token"], Value::Null);
    }
    let account = account_of(&world, "admin").await;
    assert_eq!(account["password_login_off_waits_for"], Value::Null);
    assert_eq!(world.log_in("alice").await.username(), "admin");
}

#[tokio::test]
async fn nobody_disconnects_their_only_way_in_while_it_is_off() {
    let mut world = world_with(PasswordLogin::Off).await;
    let bob = world.token_of("bob").await;
    world.connect(&bob, "ben").await;
    world.connect_admin().await;

    for username in ["admin", "bob"] {
        let account = account_of(&world, username).await;
        assert_eq!(
            account["connection"]["disconnect_lock"],
            "password_login_off"
        );
        let token = world.token_of(username).await;
        let refused = world.call("DELETE", "/account/connection", &token).await;
        assert_eq!(refused.status, StatusCode::CONFLICT);
        assert_ne!(
            account_of(&world, username).await["connection"],
            Value::Null
        );
    }

    restart(&mut world, PasswordLogin::On);
    let admin = world.token_of("admin").await;
    let gone = world.call("DELETE", "/account/connection", &admin).await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn whoever_is_logged_in_stays_logged_in_when_it_is_turned_off() {
    let world = world_with(PasswordLogin::Off).await;
    let login = log_in_with(&world, "bob", PASSWORD).await;
    let session = login.body["token"].as_str().unwrap();
    let api_token = api_tokens::issue(&world.db, login.user_id(), "script").await;
    world.connect_admin().await;
    for token in [session, &api_token.unwrap().token] {
        let account = world.call("GET", "/account", token).await;
        assert_eq!(account.body["username"], "bob");
    }
}

#[tokio::test]
async fn turned_on_again_it_lets_the_admin_in_while_the_provider_is_down() {
    let mut world = world_with(PasswordLogin::Off).await;
    world.connect_admin().await;
    world.switch_on("no_answer").await;
    let refused = log_in_with(&world, "admin", PASSWORD).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);

    restart(&mut world, PasswordLogin::On);
    let admin = log_in_with(&world, "admin", PASSWORD).await;
    assert_eq!(admin.username(), "admin");
}
