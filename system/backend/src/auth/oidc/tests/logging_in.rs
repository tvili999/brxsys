use super::*;

#[tokio::test]
async fn a_connected_account_logs_in_as_its_user() {
    let world = World::new().await;
    world.connect_admin().await;
    let admin = world.user("admin").await;

    let answer = world.log_in("alice").await;
    assert_eq!(answer.user_id(), admin.id);
    assert_eq!(answer.body["outcome"], "logged_in");
    let token = answer.body["token"].as_str().unwrap();
    assert_eq!(world.jwt.verify(token).unwrap().sub, admin.id.to_string());
    assert!(answer.cookie.unwrap().contains("brxsys-oidc=; "));
    assert_eq!(world.user_count().await, 2);
}

#[tokio::test]
async fn nobody_new_gets_in_before_the_admin_is_connected() {
    let world = World::new().await;
    let bob = world.token_of("bob").await;
    world.connect(&bob, "ben").await;

    for person in ["alice", "admin"] {
        let answer = world.log_in(person).await;
        assert_eq!(answer.status, StatusCode::FORBIDDEN);
        assert_eq!(answer.failure(), "admin_not_connected");
    }
    assert_eq!(world.user_count().await, 2);
}

#[tokio::test]
async fn a_member_of_the_group_gets_a_user_at_the_first_login() {
    let world = World::new().await;
    world.connect_admin().await;

    let first = world.log_in("ben").await;
    assert_eq!(first.username(), "ben");
    assert_eq!(world.user_count().await, 3);
    assert!(!world.user("ben").await.has_password);

    let second = world.log_in("ben").await;
    assert_eq!(second.user_id(), first.user_id());
    assert_eq!(world.user_count().await, 3);
}

#[tokio::test]
async fn two_first_logins_at_once_make_one_user() {
    let world = World::new().await;
    world.connect_admin().await;
    let one = world.choose("ben", &world.start().await).await;
    let two = world.choose("ben", &world.start().await).await;
    let (one, two) = tokio::join!(world.finish(&one, None), world.finish(&two, None));
    assert_eq!(one.user_id(), two.user_id());
    assert_eq!(world.user_count().await, 3);
}

#[tokio::test]
async fn a_name_at_the_provider_never_leads_to_an_existing_user() {
    let world = World::new().await;
    world.connect_admin().await;
    let answer = world.log_in("admin").await;
    assert_eq!(answer.username(), "admin-2");
    assert_ne!(answer.user_id(), world.user("admin").await.id);
    assert_eq!(world.log_in("12345").await.username(), "user-12345");
    assert_eq!(
        world.log_in("zo%C3%A9.%C5%91ri").await.username(),
        "zo-.-ri"
    );
}

#[tokio::test]
async fn someone_outside_the_group_is_refused() {
    let world = World::new().await;
    world.connect_admin().await;
    let answer = world.log_in("cara").await;
    assert_eq!(answer.status, StatusCode::FORBIDDEN);
    assert_eq!(answer.failure(), "not_in_group");
    assert_eq!(world.user_count().await, 2);
}

#[tokio::test]
async fn a_connected_account_is_refused_once_it_left_the_group() {
    let mut world = World::new().await;
    world.connect_admin().await;
    world.restart_with_group(Some("staff"));
    assert_eq!(world.log_in("alice").await.failure(), "not_in_group");

    world.restart_with_group(Some(GROUP));
    world.switch_on("missing_groups").await;
    assert_eq!(world.log_in("alice").await.failure(), "not_in_group");
    world.switch_off("missing_groups").await;
    assert_eq!(world.log_in("alice").await.username(), "admin");
}

#[tokio::test]
async fn without_a_group_only_connected_accounts_get_in() {
    let mut world = World::new().await;
    world.connect_admin().await;
    world.restart_with_group(None);
    assert_eq!(world.log_in("alice").await.username(), "admin");
    assert_eq!(world.log_in("ben").await.failure(), "not_connected");
    assert_eq!(world.user_count().await, 2);
}

#[tokio::test]
async fn a_restart_in_the_middle_does_not_break_the_login() {
    let mut world = World::new().await;
    world.connect_admin().await;
    let returned = world.choose("alice", &world.start().await).await;
    world.restart_with_group(Some(GROUP));
    assert_eq!(world.finish(&returned, None).await.username(), "admin");
}
