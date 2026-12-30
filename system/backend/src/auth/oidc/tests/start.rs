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

#[tokio::test]
async fn sends_the_browser_to_the_provider() {
    let world = World::new().await;
    let started = world.start().await;
    assert_eq!(started.status, StatusCode::OK);

    let url = started.body["url"].as_str().unwrap();
    assert!(url.starts_with(&format!("{}/application/o/authorize/?", world.mock)));
    for (name, value) in [
        ("response_type", "code"),
        ("client_id", CLIENT_ID),
        ("redirect_uri", "https://brx.example.com/login/callback"),
        ("scope", "openid profile"),
        ("code_challenge_method", "S256"),
    ] {
        assert_eq!(parameter(url, name).as_deref(), Some(value), "{name}");
    }

    let again = world.start().await;
    let other_url = again.body["url"].as_str().unwrap();
    for name in ["state", "nonce", "code_challenge"] {
        assert!(parameter(url, name).unwrap().len() >= 43, "{name}");
        assert_ne!(parameter(url, name), parameter(other_url, name), "{name}");
    }
}

#[tokio::test]
async fn keeps_the_login_in_a_cookie_that_is_no_login_token() {
    let world = World::new().await;
    let cookie = world.start().await.cookie.unwrap();
    let (value, attributes) = cookie.split_once("; ").unwrap();
    assert_eq!(
        attributes,
        "HttpOnly; SameSite=Lax; Path=/api/auth/oidc; Max-Age=600; Secure"
    );
    let sealed = value.strip_prefix("brxsys-oidc=").unwrap();
    assert!(world.jwt.verify(sealed).is_none());
}

#[tokio::test]
async fn the_cookie_works_without_https_too() {
    let world = World::new().await;
    let request = Request::post("/oidc/login").header(header::ORIGIN, "http://localhost:8080");
    let started = world.send(request.body(Body::empty()).unwrap()).await;
    assert!(!started.cookie.unwrap().contains("Secure"));
    assert_eq!(
        parameter(started.body["url"].as_str().unwrap(), "redirect_uri").unwrap(),
        "http://localhost:8080/login/callback"
    );
}

#[tokio::test]
async fn refuses_to_start_without_the_origin_of_a_page() {
    let world = World::new().await;
    for origin in [None, Some("null"), Some("ftp://brx.example.com")] {
        let mut request = Request::post("/oidc/login");
        if let Some(origin) = origin {
            request = request.header(header::ORIGIN, origin);
        }
        let started = world.send(request.body(Body::empty()).unwrap()).await;
        assert_eq!(started.status, StatusCode::BAD_REQUEST, "{origin:?}");
    }
}

#[tokio::test]
async fn there_is_nothing_to_start_without_a_provider() {
    let mut world = World::new().await;
    world.restart_with(None);
    assert_eq!(world.start().await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn says_when_the_provider_is_down() {
    let nobody_listens = World::with_provider_at("http://127.0.0.1:1".into()).await;
    let started = nobody_listens.start().await;
    assert_eq!(started.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(started.failure(), "unreachable");

    for switched_on in ["no_answer", "server_error"] {
        let world = World::new().await;
        world.switch_on(switched_on).await;
        assert_eq!(world.start().await.failure(), "unreachable");
    }
}

#[tokio::test]
async fn refuses_a_provider_that_is_another_issuer() {
    let mut world = World::new().await;
    let mut settings = settings_for(&world.mock, None);
    settings.issuer = settings.issuer.trim_end_matches('/').into();
    world.restart_with(Some(settings));
    assert_eq!(world.start().await.failure(), "invalid_answer");
}
