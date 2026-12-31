use super::*;

#[tokio::test]
async fn each_failure_of_the_provider_is_told_and_the_next_try_works() {
    let world = World::new().await;
    world.connect_admin().await;
    for (switched_on, expected) in [
        ("no_answer", "unreachable"),
        ("server_error", "unreachable"),
        ("invalid_grant", "invalid_answer"),
        ("wrong_nonce", "invalid_answer"),
        ("wrong_signature", "invalid_answer"),
        ("wrong_issuer", "invalid_answer"),
        ("wrong_audience", "invalid_answer"),
        ("expired_token", "invalid_answer"),
        ("missing_groups", "not_in_group"),
    ] {
        let returned = world.choose("alice", &world.start().await).await;
        world.switch_on(switched_on).await;
        let answer = world.finish(&returned, None).await;
        assert_eq!(answer.failure(), expected, "{switched_on}");
        assert_eq!(answer.body["token"], Value::Null);
        world.switch_off(switched_on).await;
        assert_eq!(world.log_in("alice").await.username(), "admin");
    }
}

#[tokio::test]
async fn a_code_works_once() {
    let world = World::new().await;
    world.connect_admin().await;
    let returned = world.choose("alice", &world.start().await).await;
    assert_eq!(world.finish(&returned, None).await.username(), "admin");
    assert_eq!(
        world.finish(&returned, None).await.failure(),
        "invalid_answer"
    );
}

#[tokio::test]
async fn only_the_browser_that_started_the_login_can_finish_it() {
    let world = World::new().await;
    world.connect_admin().await;
    let mine = world.choose("alice", &world.start().await).await;
    let theirs = world.choose("ben", &world.start().await).await;

    let sent_to_me = Return {
        cookie: mine.cookie.clone(),
        code: theirs.code,
        state: theirs.state,
    };
    assert_eq!(world.finish(&sent_to_me, None).await.failure(), "expired");

    let token = world.token_of("admin").await;
    for cookie in [
        String::new(),
        "brxsys-oidc=forged".into(),
        format!("brxsys-oidc={token}"),
    ] {
        let returned = Return {
            cookie,
            code: mine.code.clone(),
            state: mine.state.clone(),
        };
        assert_eq!(world.finish(&returned, None).await.failure(), "expired");
    }
    assert_eq!(world.finish(&mine, None).await.username(), "admin");
}

#[tokio::test]
async fn a_login_does_not_go_on_at_another_provider() {
    let mut world = World::new().await;
    let returned = world.choose("alice", &world.start().await).await;
    world.restart_with(Some(settings_for("http://127.0.0.1:1", Some(GROUP))));
    assert_eq!(world.finish(&returned, None).await.failure(), "expired");
}
