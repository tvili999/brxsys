//! Web Push notifications: the system's VAPID key, the devices (browsers) users register to get
//! notifications on, sending notifications to them, and the history of what each user was sent.
//! Each signed-in user sees and manages only their own devices and notifications; any caller may
//! notify any user.

mod devices;
mod history;
mod push;
mod send;
mod vapid;

use std::{sync::Arc, time::Duration};

use axum::{
    Json, Router,
    extract::State,
    routing::{delete, get, patch, post},
};
use serde::Serialize;
use sqlx::SqlitePool;

use crate::auth::{AuthState, AuthUser, Jwt};

pub use history::sweep_periodically;
pub use vapid::Vapid;

/// The notifications API's state.
#[derive(Clone)]
pub struct Notifications {
    db: SqlitePool,
    jwt: Arc<Jwt>,
    vapid: Arc<Vapid>,
    /// For the push services.
    http: reqwest::Client,
    /// How long one push service may take to answer.
    push_timeout: Duration,
    rate_limit: Arc<send::RateLimit>,
}

/// A push service that doesn't answer in this time counts as failed.
const PUSH_TIMEOUT: Duration = Duration::from_secs(10);

impl Notifications {
    /// Loads the VAPID key, generating it on first start.
    pub async fn new(db: SqlitePool, jwt: Arc<Jwt>) -> Result<Self, String> {
        let vapid = Arc::new(Vapid::load(&db).await?);
        let http = http_client()
            .build()
            .map_err(|err| format!("failed to build the HTTP client: {err}"))?;
        Ok(Self {
            db,
            jwt,
            vapid,
            http,
            push_timeout: PUSH_TIMEOUT,
            rate_limit: Arc::default(),
        })
    }
}

/// The client for the push services.
fn http_client() -> reqwest::ClientBuilder {
    // reqwest's TLS needs a crypto provider (tests build this without main).
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    reqwest::Client::builder()
        // Push services answer directly; a redirect isn't one.
        .redirect(reqwest::redirect::Policy::none())
}

impl AuthState for Notifications {
    fn db(&self) -> &SqlitePool {
        &self.db
    }

    fn jwt(&self) -> &Jwt {
        &self.jwt
    }
}

pub fn router() -> Router<Notifications> {
    Router::new()
        .route(
            "/",
            post(send::send).get(history::list).delete(history::clear),
        )
        .route("/seen", post(history::seen))
        .route("/{id}", delete(history::remove))
        .route("/vapid-key", get(vapid_key))
        .route("/devices", get(devices::list).post(devices::register))
        .route(
            "/devices/{id}",
            patch(devices::rename).delete(devices::remove),
        )
}

#[derive(Serialize)]
struct VapidKey {
    /// base64url, for `pushManager.subscribe({ applicationServerKey })`.
    public_key: String,
}

async fn vapid_key(_user: AuthUser, State(state): State<Notifications>) -> Json<VapidKey> {
    Json(VapidKey {
        public_key: state.vapid.public_key().to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use axum::{
        body::Body,
        http::{
            Request, StatusCode,
            header::{AUTHORIZATION, CONTENT_TYPE, USER_AGENT},
        },
    };
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use sea_query::{Expr, ExprTrait, Iden, Query};
    use serde_json::{Value, json};
    use tower::ServiceExt;

    use super::*;
    use crate::{auth::package_tokens, db, db::BuildSqlite, users};

    const ANDROID_CHROME: &str = "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, \
        like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36";

    struct Setup {
        app: Router,
        db: SqlitePool,
        alice: String,
        alice_id: i64,
        bob: String,
        /// Alice inside a package page.
        scoped: String,
        package: String,
        _temp: tempfile::TempDir,
    }

    async fn setup() -> Setup {
        let temp = tempfile::tempdir().unwrap();
        let pool = db::connect(&temp.path().join("db.sqlite")).await.unwrap();
        db::migrate(&pool).await.unwrap();
        let jwt = Arc::new(Jwt::new(b"test secret"));
        let mut tokens = Vec::new();
        for name in ["alice", "bob"] {
            users::upsert(&pool, name, "hash").await.unwrap();
            let user = users::find_by_username(&pool, name).await.unwrap().unwrap();
            tokens.push((user.id, jwt.issue(&user).unwrap()));
        }
        let (bob_id, bob) = tokens.pop().unwrap();
        let (alice_id, alice) = tokens.pop().unwrap();
        assert_ne!(alice_id, bob_id);
        let scoped = jwt.issue_scoped(alice_id, "alice", "agent").unwrap();
        let package = package_tokens::issue(&pool, "demo").await.unwrap();
        let mut notifications = Notifications::new(pool.clone(), jwt).await.unwrap();
        notifications.push_timeout = Duration::from_millis(1000);
        Setup {
            app: Router::new().nest("/api/notifications", router().with_state(notifications)),
            db: pool,
            alice,
            alice_id,
            bob,
            scoped,
            package,
            _temp: temp,
        }
    }

    async fn call(
        app: &Router,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
        user_agent: Option<&str>,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method(method)
            .uri(format!("/api/notifications{path}"));
        if let Some(token) = token {
            request = request.header(AUTHORIZATION, format!("Bearer {token}"));
        }
        if let Some(user_agent) = user_agent {
            request = request.header(USER_AGENT, user_agent);
        }
        let body = match body {
            Some(body) => {
                request = request.header(CONTENT_TYPE, "application/json");
                Body::from(body.to_string())
            }
            None => Body::empty(),
        };
        let response = app
            .clone()
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    /// A browser subscription's keys: a real P-256 public key and a 16-byte auth secret.
    fn keys(seed: u8) -> Value {
        let key = p256::SecretKey::from_slice(&[seed; 32]).unwrap();
        let point =
            p256::elliptic_curve::sec1::ToEncodedPoint::to_encoded_point(&key.public_key(), false);
        json!({
            "p256dh": URL_SAFE_NO_PAD.encode(point),
            "auth": URL_SAFE_NO_PAD.encode([seed; 16]),
        })
    }

    fn subscription(endpoint: &str, seed: u8) -> Value {
        json!({ "endpoint": endpoint, "keys": keys(seed) })
    }

    async fn list(app: &Router, token: &str) -> Vec<Value> {
        let (status, body) = call(app, "GET", "/devices", Some(token), None, None).await;
        assert_eq!(status, StatusCode::OK);
        body.as_array().unwrap().clone()
    }

    async fn stored_keys(db: &SqlitePool, id: i64) -> (String, String) {
        sqlx::query_as::<_, (String, String)>("SELECT p256dh, auth FROM push_devices WHERE id = ?")
            .bind(id)
            .fetch_one(db)
            .await
            .unwrap()
    }

    const ENDPOINT: &str = "https://fcm.googleapis.com/fcm/send/abc:123";

    #[tokio::test]
    async fn serves_the_vapid_public_key_to_users() {
        let s = setup().await;
        let (status, body) = call(&s.app, "GET", "/vapid-key", Some(&s.alice), None, None).await;
        assert_eq!(status, StatusCode::OK);
        let key = body["public_key"].as_str().unwrap();
        assert_eq!(URL_SAFE_NO_PAD.decode(key).unwrap().len(), 65);

        let (status, _) = call(&s.app, "GET", "/vapid-key", None, None, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let (status, _) = call(&s.app, "GET", "/vapid-key", Some(&s.package), None, None).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn registers_and_re_registers_a_device() {
        let s = setup().await;
        let (status, device) = call(
            &s.app,
            "POST",
            "/devices",
            Some(&s.alice),
            Some(subscription(ENDPOINT, 1)),
            Some(ANDROID_CHROME),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        let id = device["id"].as_i64().unwrap();
        assert_eq!(device["endpoint"], ENDPOINT);
        assert_eq!(device["name"], "Chrome on Android");
        assert!(device["created_at"].as_str().unwrap().ends_with('Z'));
        assert_eq!(device["last_used_at"], Value::Null);
        assert!(device.get("keys").is_none() && device.get("auth").is_none());
        assert_eq!(list(&s.app, &s.alice).await, std::slice::from_ref(&device));

        // Renamed, then registered again with new keys (the browser renewed its subscription):
        // the same row is updated and keeps its name.
        let (status, _) = call(
            &s.app,
            "PATCH",
            &format!("/devices/{id}"),
            Some(&s.alice),
            Some(json!({ "name": "  My phone " })),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (status, again) = call(
            &s.app,
            "POST",
            "/devices",
            Some(&s.scoped),
            Some(subscription(ENDPOINT, 2)),
            Some(ANDROID_CHROME),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(again["id"], id);
        assert_eq!(again["name"], "My phone");
        assert_eq!(again["created_at"], device["created_at"]);
        let new_keys = keys(2);
        assert_eq!(
            stored_keys(&s.db, id).await,
            (
                new_keys["p256dh"].as_str().unwrap().to_owned(),
                new_keys["auth"].as_str().unwrap().to_owned()
            )
        );

        // A name given with the registration replaces it.
        let mut named = subscription(ENDPOINT, 2);
        named["name"] = json!("Work phone");
        let (status, again) = call(
            &s.app,
            "POST",
            "/devices",
            Some(&s.alice),
            Some(named),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(again["name"], "Work phone");
        assert_eq!(list(&s.app, &s.alice).await.len(), 1);

        // Another browser is another device; without a user agent it's just "Device".
        let (status, other) = call(
            &s.app,
            "POST",
            "/devices",
            Some(&s.alice),
            Some(subscription(
                "https://updates.push.services.mozilla.com/wpush/v2/x",
                3,
            )),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(other["name"], "Device");
        let devices = list(&s.app, &s.alice).await;
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0]["id"], other["id"], "newest first");
    }

    #[tokio::test]
    async fn padded_keys_are_stored_without_padding() {
        let s = setup().await;
        let mut body = subscription(ENDPOINT, 1);
        let auth = body["keys"]["auth"].as_str().unwrap().to_owned();
        body["keys"]["auth"] = json!(format!("{auth}=="));
        let (status, device) =
            call(&s.app, "POST", "/devices", Some(&s.alice), Some(body), None).await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(
            stored_keys(&s.db, device["id"].as_i64().unwrap()).await.1,
            auth
        );
    }

    #[tokio::test]
    async fn refuses_bad_registrations() {
        let s = setup().await;
        let good = keys(1);
        let point = URL_SAFE_NO_PAD
            .decode(good["p256dh"].as_str().unwrap())
            .unwrap();
        let mut not_on_curve = point.clone();
        not_on_curve[64] ^= 1;
        let cases = [
            json!({ "endpoint": "http://push.example.com/x", "keys": good }),
            json!({ "endpoint": "not a url", "keys": good }),
            json!({ "endpoint": "https:///nohost", "keys": good }),
            json!({ "endpoint": format!("https://push.example.com/{}", "x".repeat(2048)), "keys": good }),
            json!({ "endpoint": ENDPOINT, "keys": { "p256dh": "!!!", "auth": good["auth"] } }),
            json!({ "endpoint": ENDPOINT, "keys": { "p256dh": URL_SAFE_NO_PAD.encode(&point[..33]), "auth": good["auth"] } }),
            json!({ "endpoint": ENDPOINT, "keys": { "p256dh": URL_SAFE_NO_PAD.encode(not_on_curve), "auth": good["auth"] } }),
            json!({ "endpoint": ENDPOINT, "keys": { "p256dh": good["p256dh"], "auth": URL_SAFE_NO_PAD.encode([1u8; 8]) } }),
            json!({ "endpoint": ENDPOINT, "keys": good, "name": "x".repeat(65) }),
        ];
        for body in cases {
            let (status, error) = call(
                &s.app,
                "POST",
                "/devices",
                Some(&s.alice),
                Some(body.clone()),
                None,
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
            assert!(error["error"].is_string(), "{body}");
        }
        // Missing fields are refused by the JSON extractor.
        let (status, _) = call(
            &s.app,
            "POST",
            "/devices",
            Some(&s.alice),
            Some(json!({ "endpoint": ENDPOINT })),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(list(&s.app, &s.alice).await.is_empty());

        // Packages have no user to register for.
        let (status, _) = call(
            &s.app,
            "POST",
            "/devices",
            Some(&s.package),
            Some(subscription(ENDPOINT, 1)),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn renames_and_deletes_only_own_devices() {
        let s = setup().await;
        let (_, device) = call(
            &s.app,
            "POST",
            "/devices",
            Some(&s.alice),
            Some(subscription(ENDPOINT, 1)),
            Some(ANDROID_CHROME),
        )
        .await;
        let path = format!("/devices/{}", device["id"]);

        // Bob doesn't see it, and can't rename or delete it.
        assert!(list(&s.app, &s.bob).await.is_empty());
        let (status, _) = call(
            &s.app,
            "PATCH",
            &path,
            Some(&s.bob),
            Some(json!({ "name": "Mine now" })),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = call(&s.app, "DELETE", &path, Some(&s.bob), None, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(list(&s.app, &s.alice).await, std::slice::from_ref(&device));

        // Alice renames it; a blank or too long name is refused.
        for name in ["", "   ", &"x".repeat(65)] {
            let (status, _) = call(
                &s.app,
                "PATCH",
                &path,
                Some(&s.alice),
                Some(json!({ "name": name })),
                None,
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{name:?}");
        }
        let (status, renamed) = call(
            &s.app,
            "PATCH",
            &path,
            Some(&s.alice),
            Some(json!({ "name": "Pixel" })),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(renamed["name"], "Pixel");
        assert_eq!(renamed["id"], device["id"]);
        assert_eq!(list(&s.app, &s.alice).await[0]["name"], "Pixel");

        let (status, _) = call(&s.app, "DELETE", &path, Some(&s.alice), None, None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert!(list(&s.app, &s.alice).await.is_empty());
        let (status, _) = call(&s.app, "DELETE", &path, Some(&s.alice), None, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = call(
            &s.app,
            "PATCH",
            "/devices/999",
            Some(&s.alice),
            Some(json!({ "name": "x" })),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn an_endpoint_registered_by_another_user_moves_to_them() {
        let s = setup().await;
        let (_, device) = call(
            &s.app,
            "POST",
            "/devices",
            Some(&s.alice),
            Some(subscription(ENDPOINT, 1)),
            None,
        )
        .await;
        call(
            &s.app,
            "PATCH",
            &format!("/devices/{}", device["id"]),
            Some(&s.alice),
            Some(json!({ "name": "Alice's phone" })),
            None,
        )
        .await;

        // Bob signs in on the same browser and registers it.
        let (status, moved) = call(
            &s.app,
            "POST",
            "/devices",
            Some(&s.bob),
            Some(subscription(ENDPOINT, 1)),
            Some(ANDROID_CHROME),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(moved["id"], device["id"]);
        assert_eq!(moved["name"], "Chrome on Android", "not Alice's name");
        assert!(list(&s.app, &s.alice).await.is_empty());
        assert_eq!(list(&s.app, &s.bob).await, [moved]);
    }

    #[tokio::test]
    async fn deleting_a_user_deletes_their_devices() {
        let s = setup().await;
        for (token, endpoint) in [(&s.alice, ENDPOINT), (&s.bob, "https://push.example.com/b")] {
            let (status, _) = call(
                &s.app,
                "POST",
                "/devices",
                Some(token),
                Some(subscription(endpoint, 1)),
                None,
            )
            .await;
            assert_eq!(status, StatusCode::CREATED);
        }

        #[derive(Iden)]
        enum Users {
            Table,
            Id,
        }
        let (sql, values) = Query::delete()
            .from_table(Users::Table)
            .and_where(Expr::col(Users::Id).eq(s.alice_id))
            .build_sqlite();
        sqlx::query_with(sql, values).execute(&s.db).await.unwrap();

        let owners: Vec<i64> = sqlx::query_scalar("SELECT user_id FROM push_devices")
            .fetch_all(&s.db)
            .await
            .unwrap();
        assert_eq!(owners.len(), 1);
        assert_ne!(owners[0], s.alice_id);
    }

    /// A push service that answers each request with the status in its path's first segment
    /// (`/410/x` → 410), or waits 3 s for `/slow/x`, and keeps what it got.
    #[derive(Clone, Default)]
    struct FakePush {
        base: String,
        received: Arc<std::sync::Mutex<Vec<Received>>>,
    }

    struct Received {
        path: String,
        headers: axum::http::HeaderMap,
        body: Vec<u8>,
    }

    impl FakePush {
        async fn start() -> Self {
            use axum::{extract::Path, http::HeaderMap, routing::post};
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let fake = FakePush {
                base: format!("http://{}", listener.local_addr().unwrap()),
                ..Default::default()
            };
            let received = Arc::clone(&fake.received);
            let app = Router::new().route(
                "/{status}/{name}",
                post(
                    move |Path((status, name)): Path<(String, String)>,
                          headers: HeaderMap,
                          body: axum::body::Bytes| {
                        let received = Arc::clone(&received);
                        async move {
                            received.lock().unwrap().push(Received {
                                path: format!("/{status}/{name}"),
                                headers,
                                body: body.to_vec(),
                            });
                            if status == "slow" {
                                tokio::time::sleep(Duration::from_secs(3)).await;
                                return StatusCode::CREATED;
                            }
                            StatusCode::from_u16(status.parse().unwrap()).unwrap()
                        }
                    },
                ),
            );
            tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
            fake
        }

        fn url(&self, path: &str) -> String {
            format!("{}{path}", self.base)
        }

        fn take(&self) -> Vec<Received> {
            let mut received = std::mem::take(&mut *self.received.lock().unwrap());
            received.sort_by(|a, b| a.path.cmp(&b.path));
            received
        }
    }

    /// Adds a device straight to the db: registering through the API takes only https endpoints,
    /// and the fake push service is plain http.
    async fn add_device(db: &SqlitePool, user_id: i64, endpoint: &str, seed: u8) -> i64 {
        let keys = keys(seed);
        sqlx::query_scalar(
            "INSERT INTO push_devices (user_id, endpoint, p256dh, auth, name) \
             VALUES (?, ?, ?, ?, 'Device') RETURNING id",
        )
        .bind(user_id)
        .bind(endpoint)
        .bind(keys["p256dh"].as_str().unwrap())
        .bind(keys["auth"].as_str().unwrap())
        .fetch_one(db)
        .await
        .unwrap()
    }

    async fn user_id(db: &SqlitePool, name: &str) -> i64 {
        users::find_by_username(db, name).await.unwrap().unwrap().id
    }

    async fn notify(app: &Router, token: Option<&str>, body: Value) -> (StatusCode, Value) {
        call(app, "POST", "", token, Some(body), None).await
    }

    /// The device's decrypted payload, as its browser would read it.
    fn decrypted(received: &Received, seed: u8) -> Value {
        let key = p256::SecretKey::from_slice(&[seed; 32]).unwrap();
        serde_json::from_slice(&push::decrypt(&received.body, &key, &[seed; 16])).unwrap()
    }

    #[tokio::test]
    async fn sends_an_encrypted_push_signed_with_the_vapid_key() {
        use p256::ecdsa::{Signature, VerifyingKey, signature::Verifier};
        let s = setup().await;
        let push = FakePush::start().await;
        let device = add_device(&s.db, s.alice_id, &push.url("/201/phone"), 1).await;
        let (_, key) = call(&s.app, "GET", "/vapid-key", Some(&s.alice), None, None).await;
        let public_key = key["public_key"].as_str().unwrap();

        let (status, result) = notify(
            &s.app,
            Some(&s.alice),
            json!({ "title": "Build done", "body": "All green <b>\"ok\"</b>", "url": "/pages/kanban/", "tag": "ci" }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(result["delivered"], 1);
        assert_eq!(result["failed"], 0);

        let received = push.take();
        assert_eq!(received.len(), 1);
        let request = &received[0];
        let header = |name: &str| request.headers[name].to_str().unwrap().to_owned();
        assert_eq!(header("ttl"), "86400");
        assert_eq!(header("urgency"), "high");
        assert_eq!(header("content-encoding"), "aes128gcm");
        assert_eq!(
            decrypted(request, 1),
            json!({ "title": "Build done", "body": "All green <b>\"ok\"</b>", "url": "/pages/kanban/", "tag": "ci" })
        );

        // Authorization: vapid t=<ES256 JWT for the push service's origin>, k=<the VAPID key>
        let authorization = header("authorization");
        let (jwt, k) = authorization
            .strip_prefix("vapid t=")
            .unwrap()
            .split_once(", k=")
            .unwrap();
        assert_eq!(k, public_key);
        let (signing_input, signature) = jwt.rsplit_once('.').unwrap();
        let verifier =
            VerifyingKey::from_sec1_bytes(&URL_SAFE_NO_PAD.decode(public_key).unwrap()).unwrap();
        let signature = Signature::from_slice(&URL_SAFE_NO_PAD.decode(signature).unwrap()).unwrap();
        verifier
            .verify(signing_input.as_bytes(), &signature)
            .unwrap();
        let (header_part, claims) = signing_input.split_once('.').unwrap();
        let jwt_header: Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(header_part).unwrap()).unwrap();
        assert_eq!(jwt_header["alg"], "ES256");
        let claims: Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(claims).unwrap()).unwrap();
        assert_eq!(claims["aud"], push.base);
        assert!(claims["sub"].as_str().unwrap().starts_with("mailto:"));
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let exp = claims["exp"].as_u64().unwrap();
        assert!(exp > now && exp <= now + 24 * 60 * 60);

        // The device was used; only the title is needed.
        let devices = list(&s.app, &s.alice).await;
        assert_eq!(devices[0]["id"], device);
        assert!(devices[0]["last_used_at"].as_str().unwrap().ends_with('Z'));
        let (status, _) = notify(&s.app, Some(&s.alice), json!({ "title": "Hi" })).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(decrypted(&push.take()[0], 1), json!({ "title": "Hi" }));
    }

    #[tokio::test]
    async fn sends_to_the_named_user_or_the_callers() {
        let s = setup().await;
        let push = FakePush::start().await;
        let bob_id = user_id(&s.db, "bob").await;
        add_device(&s.db, s.alice_id, &push.url("/201/alice"), 1).await;
        add_device(&s.db, bob_id, &push.url("/201/bob"), 2).await;

        // An explicit user, from a user or from a package without one.
        for token in [&s.alice, &s.package] {
            let (status, result) = notify(
                &s.app,
                Some(token),
                json!({ "title": "To Bob", "user": "bob" }),
            )
            .await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(result["delivered"], 1);
            let received = push.take();
            assert_eq!(received.len(), 1);
            assert_eq!(received[0].path, "/201/bob");
            assert_eq!(decrypted(&received[0], 2)["title"], "To Bob");
        }

        // Else the token's user: a user's own token, or the user inside a package.
        for (token, path) in [(&s.bob, "/201/bob"), (&s.scoped, "/201/alice")] {
            let (status, _) = notify(&s.app, Some(token), json!({ "title": "Me" })).await;
            assert_eq!(status, StatusCode::OK);
            let received = push.take();
            assert_eq!(received.len(), 1);
            assert_eq!(received[0].path, path);
        }

        // A package token has no user to fall back on.
        let (status, error) = notify(&s.app, Some(&s.package), json!({ "title": "Me" })).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(error["error"], "no user: pass \"user\"");

        let (status, _) = notify(
            &s.app,
            Some(&s.alice),
            json!({ "title": "x", "user": "nobody" }),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = notify(&s.app, None, json!({ "title": "x" })).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert!(push.take().is_empty());

        // A user without devices: nothing to deliver, and that's fine.
        users::upsert(&s.db, "carol", "hash").await.unwrap();
        let (status, result) = notify(
            &s.app,
            Some(&s.alice),
            json!({ "title": "x", "user": "carol" }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(result["delivered"], 0);
        assert_eq!(result["failed"], 0);
    }

    #[tokio::test]
    async fn deletes_gone_devices_and_counts_failures_without_waiting_for_slow_ones() {
        let s = setup().await;
        let push = FakePush::start().await;
        let mut ids = Vec::new();
        for (seed, path) in ["/410/a", "/404/b", "/500/c", "/slow/d", "/201/e"]
            .into_iter()
            .enumerate()
        {
            ids.push(add_device(&s.db, s.alice_id, &push.url(path), seed as u8 + 1).await);
        }
        // A device whose push service isn't there at all.
        let closed = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let closed_url = format!("http://{}/x", closed.local_addr().unwrap());
        drop(closed);
        ids.push(add_device(&s.db, s.alice_id, &closed_url, 9).await);

        let started = std::time::Instant::now();
        let (status, result) = notify(&s.app, Some(&s.alice), json!({ "title": "x" })).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(result["delivered"], 1);
        assert_eq!(result["failed"], 5);
        // The slow one was given up on after the (test's 1 s) timeout, not waited for.
        assert!(started.elapsed() < Duration::from_millis(2500));
        assert_eq!(push.take().len(), 5);

        // 404 and 410 deleted their devices; the others stay, and only the delivered one is used.
        let devices = list(&s.app, &s.alice).await;
        let left: Vec<i64> = devices.iter().map(|d| d["id"].as_i64().unwrap()).collect();
        assert_eq!(left, [ids[5], ids[4], ids[3], ids[2]]);
        let used: Vec<bool> = devices
            .iter()
            .map(|d| !d["last_used_at"].is_null())
            .collect();
        assert_eq!(used, [false, true, false, false]);
    }

    #[tokio::test]
    async fn refuses_bad_notifications() {
        let s = setup().await;
        let push = FakePush::start().await;
        add_device(&s.db, s.alice_id, &push.url("/201/a"), 1).await;
        let cases = [
            json!({ "title": "" }),
            json!({ "title": "  \n" }),
            json!({ "title": "x".repeat(201) }),
            json!({ "title": "x", "body": "x".repeat(2001) }),
            json!({ "title": "x", "url": "x".repeat(501) }),
            json!({ "title": "x", "tag": "x".repeat(101) }),
            // Within the character limits, but too many bytes for one push.
            json!({ "title": "x", "body": "😀".repeat(2000) }),
        ];
        for body in cases {
            let (status, error) = notify(&s.app, Some(&s.alice), body.clone()).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
            assert!(error["error"].is_string(), "{body}");
        }
        let (status, _) = notify(&s.app, Some(&s.alice), json!({ "body": "no title" })).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(push.take().is_empty());

        // The limits themselves are fine.
        let (status, result) = notify(
            &s.app,
            Some(&s.alice),
            json!({
                "title": "é".repeat(200),
                "body": "x".repeat(2000),
                "url": "u".repeat(500),
                "tag": "t".repeat(100),
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(result["delivered"], 1);
    }

    #[tokio::test]
    async fn limits_notifications_per_recipient() {
        let s = setup().await;
        for _ in 0..30 {
            let (status, _) = notify(
                &s.app,
                Some(&s.alice),
                json!({ "title": "x", "user": "bob" }),
            )
            .await;
            assert_eq!(status, StatusCode::OK);
        }
        let (status, error) = notify(
            &s.app,
            Some(&s.alice),
            json!({ "title": "x", "user": "bob" }),
        )
        .await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        assert!(error["error"].as_str().unwrap().contains("bob"));
        // It's Bob's limit, whoever sends.
        let (status, _) = notify(&s.app, Some(&s.bob), json!({ "title": "x" })).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        // Alice can still be notified.
        let (status, _) = notify(
            &s.app,
            Some(&s.bob),
            json!({ "title": "x", "user": "alice" }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }

    /// The caller's notification history: the list and the unseen count.
    async fn history(app: &Router, token: &str) -> (Vec<Value>, i64) {
        let (status, body) = call(app, "GET", "", Some(token), None, None).await;
        assert_eq!(status, StatusCode::OK);
        (
            body["notifications"].as_array().unwrap().clone(),
            body["unseen"].as_i64().unwrap(),
        )
    }

    fn ids(notifications: &[Value]) -> Vec<i64> {
        notifications
            .iter()
            .map(|n| n["id"].as_i64().unwrap())
            .collect()
    }

    /// Sends a notification and returns its stored id.
    async fn sent(app: &Router, token: &str, body: Value) -> i64 {
        let (status, result) = notify(app, Some(token), body).await;
        assert_eq!(status, StatusCode::OK);
        result["id"].as_i64().unwrap()
    }

    async fn stored_count(db: &SqlitePool) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM notifications")
            .fetch_one(db)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn stores_notifications_even_without_devices() {
        let s = setup().await;
        let push = FakePush::start().await;
        add_device(&s.db, s.alice_id, &push.url("/201/alice"), 1).await;

        // Bob has no devices: nothing is delivered, but it's in his history.
        let (status, result) = notify(
            &s.app,
            Some(&s.package),
            json!({ "title": "Build done", "body": "All green", "url": "/pages/kanban/", "tag": "ci", "user": "bob" }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(result["delivered"], 0);
        let id = result["id"].as_i64().unwrap();
        let (list, unseen) = history(&s.app, &s.bob).await;
        assert_eq!(unseen, 1);
        assert_eq!(list.len(), 1);
        let n = &list[0];
        assert_eq!(n["id"], id);
        assert_eq!(n["title"], "Build done");
        assert_eq!(n["body"], "All green");
        assert_eq!(n["url"], "/pages/kanban/");
        assert_eq!(n["tag"], "ci");
        assert!(n["created_at"].as_str().unwrap().ends_with('Z'));
        assert_eq!(n["seen_at"], Value::Null);

        // Alice's is delivered and stored too, with just a title.
        let (status, result) = notify(&s.app, Some(&s.alice), json!({ "title": "Hi" })).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(result["delivered"], 1);
        let (list, _) = history(&s.app, &s.scoped).await;
        assert_eq!(ids(&list), [result["id"].as_i64().unwrap()]);
        assert_eq!(list[0]["body"], Value::Null);
        assert_eq!(list[0]["tag"], Value::Null);

        // Refused and rate-limited notifications aren't stored.
        let (status, _) = notify(&s.app, Some(&s.alice), json!({ "title": " " })).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(stored_count(&s.db).await, 2);
    }

    #[tokio::test]
    async fn only_users_have_a_history() {
        let s = setup().await;
        for (method, path) in [
            ("GET", ""),
            ("DELETE", ""),
            ("POST", "/seen"),
            ("DELETE", "/1"),
        ] {
            let (status, _) = call(&s.app, method, path, None, None, None).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {path}");
            let (status, _) = call(&s.app, method, path, Some(&s.package), None, None).await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}");
        }
    }

    #[tokio::test]
    async fn a_tag_replaces_the_stored_notification() {
        let s = setup().await;
        let first = sent(&s.app, &s.alice, json!({ "title": "Build 1", "tag": "ci" })).await;
        let other = sent(&s.app, &s.alice, json!({ "title": "Deploy", "tag": "cd" })).await;
        let untagged = sent(&s.app, &s.alice, json!({ "title": "Hello" })).await;
        let bobs = sent(&s.app, &s.bob, json!({ "title": "Bob's build", "tag": "ci" })).await;
        let second = sent(&s.app, &s.alice, json!({ "title": "Build 2", "tag": "ci" })).await;
        assert_ne!(first, second);

        let (list, unseen) = history(&s.app, &s.alice).await;
        assert_eq!(ids(&list), [second, untagged, other]);
        assert_eq!(list[0]["title"], "Build 2");
        assert_eq!(unseen, 3);
        // Another user's notification with the same tag stays.
        assert_eq!(ids(&history(&s.app, &s.bob).await.0), [bobs]);
        let (status, _) = call(
            &s.app,
            "DELETE",
            &format!("/{first}"),
            Some(&s.alice),
            None,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn lists_only_your_own_notifications_newest_first() {
        let s = setup().await;
        let a1 = sent(&s.app, &s.alice, json!({ "title": "a1" })).await;
        let b1 = sent(&s.app, &s.alice, json!({ "title": "b1", "user": "bob" })).await;
        let a2 = sent(&s.app, &s.bob, json!({ "title": "a2", "user": "alice" })).await;
        assert_eq!(ids(&history(&s.app, &s.alice).await.0), [a2, a1]);
        assert_eq!(ids(&history(&s.app, &s.scoped).await.0), [a2, a1]);
        assert_eq!(ids(&history(&s.app, &s.bob).await.0), [b1]);
    }

    #[tokio::test]
    async fn marks_notifications_as_seen() {
        let s = setup().await;
        let one = sent(&s.app, &s.alice, json!({ "title": "1" })).await;
        let two = sent(&s.app, &s.alice, json!({ "title": "2" })).await;
        let three = sent(&s.app, &s.alice, json!({ "title": "3" })).await;
        let bobs = sent(&s.app, &s.bob, json!({ "title": "b" })).await;

        // Just the given ids, and only the caller's.
        let (status, _) = call(
            &s.app,
            "POST",
            "/seen",
            Some(&s.alice),
            Some(json!({ "ids": [one, bobs, 9999] })),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (list, unseen) = history(&s.app, &s.alice).await;
        assert_eq!(unseen, 2);
        let seen_at = list[2]["seen_at"].as_str().unwrap().to_owned();
        assert!(seen_at.ends_with('Z'));
        assert_eq!(list[0]["seen_at"], Value::Null);
        assert_eq!(history(&s.app, &s.bob).await.1, 1);

        // No ids marks none; bad bodies are refused.
        for body in [json!({ "ids": [] }), json!({ "ids": "all" }), json!([1])] {
            let expected = if body["ids"] == json!([]) {
                StatusCode::NO_CONTENT
            } else {
                StatusCode::BAD_REQUEST
            };
            let (status, _) =
                call(&s.app, "POST", "/seen", Some(&s.alice), Some(body.clone()), None).await;
            assert_eq!(status, expected, "{body}");
        }
        let too_many: Vec<i64> = (0..1001).collect();
        let (status, _) = call(
            &s.app,
            "POST",
            "/seen",
            Some(&s.alice),
            Some(json!({ "ids": too_many })),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(history(&s.app, &s.alice).await.1, 2);

        // An earlier seen time stays when all are marked; without a body, or with `{}`.
        sqlx::query("UPDATE notifications SET seen_at = '2000-01-01 00:00:00' WHERE id = ?")
            .bind(one)
            .execute(&s.db)
            .await
            .unwrap();
        let (status, _) = call(&s.app, "POST", "/seen", Some(&s.alice), None, None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (list, unseen) = history(&s.app, &s.alice).await;
        assert_eq!(unseen, 0);
        assert_eq!(ids(&list), [three, two, one]);
        assert_eq!(list[2]["seen_at"], "2000-01-01T00:00:00Z");
        assert!(list[0]["seen_at"].is_string() && list[1]["seen_at"].is_string());
        // Bob's stays unseen; `{}` marks all of his.
        assert_eq!(history(&s.app, &s.bob).await.1, 1);
        let (status, _) =
            call(&s.app, "POST", "/seen", Some(&s.bob), Some(json!({})), None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert_eq!(history(&s.app, &s.bob).await.1, 0);
    }

    #[tokio::test]
    async fn clears_one_or_all_of_your_own_notifications() {
        let s = setup().await;
        let one = sent(&s.app, &s.alice, json!({ "title": "1" })).await;
        let two = sent(&s.app, &s.alice, json!({ "title": "2" })).await;
        let three = sent(&s.app, &s.alice, json!({ "title": "3" })).await;
        let bobs = sent(&s.app, &s.bob, json!({ "title": "b" })).await;

        // Someone else's is not found, and stays.
        let (status, _) = call(&s.app, "DELETE", &format!("/{one}"), Some(&s.bob), None, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) =
            call(&s.app, "DELETE", &format!("/{one}"), Some(&s.alice), None, None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert_eq!(ids(&history(&s.app, &s.alice).await.0), [three, two]);
        let (status, _) =
            call(&s.app, "DELETE", &format!("/{one}"), Some(&s.alice), None, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = call(&s.app, "DELETE", "/999", Some(&s.alice), None, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        // Clearing all clears only the caller's.
        let (status, _) = call(&s.app, "DELETE", "", Some(&s.scoped), None, None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        assert_eq!(history(&s.app, &s.alice).await, (vec![], 0));
        assert_eq!(ids(&history(&s.app, &s.bob).await.0), [bobs]);
    }

    #[tokio::test]
    async fn expired_notifications_are_left_out_and_swept() {
        let s = setup().await;
        let old = sent(&s.app, &s.alice, json!({ "title": "old" })).await;
        let older = sent(&s.app, &s.bob, json!({ "title": "older" })).await;
        let nearly = sent(&s.app, &s.alice, json!({ "title": "nearly" })).await;
        let new = sent(&s.app, &s.alice, json!({ "title": "new" })).await;
        let age = |id: i64, modifier: &'static str| {
            let db = s.db.clone();
            async move {
                sqlx::query(
                    "UPDATE notifications SET created_at = datetime('now', '-3 days', ?) \
                     WHERE id = ?",
                )
                .bind(modifier)
                .bind(id)
                .execute(&db)
                .await
                .unwrap();
            }
        };
        assert_eq!(history::EXPIRY, Duration::from_secs(3 * 24 * 60 * 60));
        age(old, "-1 minute").await;
        age(older, "-2 days").await;
        age(nearly, "+5 minutes").await;

        // Before the sweep: still stored, but not listed or counted.
        assert_eq!(stored_count(&s.db).await, 4);
        let (list, unseen) = history(&s.app, &s.alice).await;
        assert_eq!(ids(&list), [new, nearly]);
        assert_eq!(unseen, 2);
        assert_eq!(history(&s.app, &s.bob).await, (vec![], 0));

        // The sweep deletes them, and only them.
        assert_eq!(history::sweep(&s.db).await.unwrap(), 2);
        let left: Vec<i64> = sqlx::query_scalar("SELECT id FROM notifications ORDER BY id")
            .fetch_all(&s.db)
            .await
            .unwrap();
        assert_eq!(left, [nearly, new]);
        assert_eq!(history::sweep(&s.db).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn keeps_only_the_newest_notifications_per_user() {
        let s = setup().await;
        let bobs = sent(&s.app, &s.bob, json!({ "title": "b" })).await;
        // A full history for Alice, straight in the db (the rate limit is far below the cap).
        sqlx::query(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?) \
             INSERT INTO notifications (user_id, title) SELECT ?, 'n' || i FROM n",
        )
        .bind(history::MAX_PER_USER as i64)
        .bind(s.alice_id)
        .execute(&s.db)
        .await
        .unwrap();
        let (list, _) = history(&s.app, &s.alice).await;
        assert_eq!(list.len() as u64, history::MAX_PER_USER);
        let oldest = *ids(&list).last().unwrap();

        let newest = sent(&s.app, &s.alice, json!({ "title": "newest" })).await;
        let (list, unseen) = history(&s.app, &s.alice).await;
        assert_eq!(list.len() as u64, history::MAX_PER_USER);
        assert_eq!(unseen as u64, history::MAX_PER_USER);
        let ids = ids(&list);
        assert_eq!(ids[0], newest);
        assert!(!ids.contains(&oldest), "the oldest went");
        assert_eq!(*ids.last().unwrap(), oldest + 1);
        // Bob's isn't touched by Alice's cap.
        assert_eq!(history(&s.app, &s.bob).await.0[0]["id"], bobs);
    }
}
