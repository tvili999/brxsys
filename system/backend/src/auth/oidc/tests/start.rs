use super::*;

#[tokio::test]
async fn the_login_page_gets_the_name_of_the_provider() {
    let options = async |world: World| {
        let request = Request::get("/options").body(Body::empty()).unwrap();
        let answer = world.send(request).await;
        assert_eq!(answer.status, StatusCode::OK);
        answer.body
    };
    assert_eq!(
        options(World::new().await).await,
        json!({ "password_login": true, "provider": { "name": "Mock" } })
    );
    let mut without_provider = World::new().await;
    without_provider.restart_with(None);
    assert_eq!(
        options(without_provider).await,
        json!({ "password_login": true, "provider": null })
    );
}
