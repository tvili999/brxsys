use std::sync::Arc;

use serde_json::{Value, json};
use tempfile::TempDir;

use crate::{
    entries, folders_api, setup_key_input, show, store::Store, temporary_api, test_api::TestApi, v1,
};

type Caller = &'static [(&'static str, &'static str)];

const USER: Caller = &[("x-brxsys-user", "1"), ("x-brxsys-source-pkg", "vault")];
const OTHER_USER: Caller = &[("x-brxsys-user", "2"), ("x-brxsys-source-pkg", "vault")];
const PACKAGE: Caller = &[("x-brxsys-source-pkg", "environment-incus")];

const TOKEN_OF_USER: Caller = &[("x-brxsys-user", "1")];
const OTHER_PACKAGES_PAGE: Caller = &[("x-brxsys-user", "1"), ("x-brxsys-source-pkg", "agent")];
const OWN_BACKEND: Caller = &[("x-brxsys-source-pkg", "vault")];
const MADE_FOR_USER: Caller = &[
    ("x-brxsys-user", "1"),
    ("x-brxsys-source-pkg", "environment-incus"),
    ("x-brxsys-for-user", "1"),
];
const MADE_FOR_USER_BY_OWN_BACKEND: Caller = &[
    ("x-brxsys-user", "1"),
    ("x-brxsys-source-pkg", "vault"),
    ("x-brxsys-for-user", "1"),
];

const KEY: &str = "JBSWY3DPEHPK3PXP";
const OTHER_KEY: &str = "GEZDGNBVGY3TQOJQ";

struct Api {
    api: TestApi,
    store: Arc<Store>,
    _dir: TempDir,
}

fn otp(value: &str) -> Value {
    json!([{ "name": "otp", "kind": "totp", "value": value }])
}

fn named(name: &str, shared: bool, fields: Value) -> Value {
    json!({ "name": name, "shared": shared, "fields": fields })
}

impl Api {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(dir.path()).await.unwrap());
        let routes = entries::router()
            .merge(folders_api::router())
            .merge(temporary_api::router())
            .merge(v1::router())
            .merge(show::api_router());
        Self {
            api: TestApi::new(routes, store.clone()),
            store,
            _dir: dir,
        }
    }

    async fn call(&self, method: &str, path: &str, body: Value) -> (u16, Value) {
        self.api.call(USER, method, path, body).await
    }

    async fn get(&self, path: &str) -> (u16, Value) {
        self.call("GET", path, Value::Null).await
    }

    async fn new_entry(&self, name: &str, shared: bool, fields: Value) -> Saved {
        let body = named(name, shared, fields);
        let (status, saved) = self.call("POST", "/api/entries", body).await;
        assert_eq!(status, 201, "{saved}");
        Saved::of("entries", &saved)
    }

    async fn new_temporary(&self, fields: Value) -> (Saved, String) {
        let body = json!({ "fields": fields });
        let (status, created) = self.call("POST", "/api/temporary", body).await;
        assert_eq!(status, 201, "{created}");
        let (_, listed) = self.get("/api/temporary").await;
        let name = created["name"].as_str().unwrap().to_owned();
        (Saved::of("temporary", &listed[0]), name)
    }

    async fn store_for_a_while(&self, caller: Caller, setup: &str) -> (u16, Value) {
        let body = json!({ "fields": otp(setup) });
        let path = "/api/v1/temporary";
        self.api.call(caller, "POST", path, body).await
    }

    async fn reads_the_code_of(&self, caller: Caller, entry: &str, setup: &str) -> bool {
        let totp = setup_key_input::parse(setup).unwrap();
        let before = totp.current_code().code;
        let path = format!("/api/v1/entries/{entry}");
        let (status, whole) = self.api.call(caller, "GET", &path, Value::Null).await;
        assert_eq!(status, 200, "{whole}");
        let (status, headers, body) = self.api.get_text(caller, &format!("{path}/otp")).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(headers["content-type"], "text/plain; charset=utf-8");
        let expires_in = headers["x-code-expires-in"].to_str().unwrap();
        assert!((1..=totp.period).contains(&expires_in.parse().unwrap()));
        let valid = [before, totp.current_code().code];
        let is_valid = |code: &str| valid.iter().any(|valid| valid == code);
        is_valid(&body) && is_valid(whole["fields"]["otp"].as_str().unwrap())
    }

    async fn gives_the_code_of(&self, saved: &Saved, setup: &str) -> bool {
        let totp = setup_key_input::parse(setup).unwrap();
        let before = totp.current_code().code;
        let (status, issued) = self.get(&saved.field).await;
        assert_eq!(status, 200, "{issued}");
        assert_eq!(issued.as_object().unwrap().len(), 3);
        assert_eq!(issued["period"], totp.period);
        assert!((1..=totp.period).contains(&issued["expires_in"].as_u64().unwrap()));
        [before, totp.current_code().code]
            .iter()
            .any(|code| issued["code"] == *code)
    }
}

struct Saved {
    path: String,
    field_id: String,
    field: String,
    setup_key: String,
}

impl Saved {
    fn of(collection: &str, entry: &Value) -> Self {
        let path = format!("/api/{collection}/{}", entry["id"].as_str().unwrap());
        let field_id = entry["fields"][0]["id"].as_str().unwrap().to_owned();
        let field = format!("{path}/fields/{field_id}");
        Self {
            setup_key: format!("{field}/setup-key"),
            field,
            path,
            field_id,
        }
    }

    fn changed_to(&self, kind: &str, value: Option<&str>) -> Value {
        let mut field = json!({ "id": self.field_id, "name": "otp", "kind": kind });
        if let Some(value) = value {
            field["value"] = value.into();
        }
        named("github", true, json!([field]))
    }
}

#[tokio::test]
async fn a_saved_key_or_link_gives_its_codes() {
    let api = Api::new().await;
    let link =
        format!("otpauth://totp/Example:bot?secret={KEY}&algorithm=SHA512&digits=8&period=60");
    for (name, setup) in [("key", "jbsw y3dp-ehpk 3pxp"), ("link", &link)] {
        let entry = api.new_entry(name, true, otp(setup)).await;
        assert!(api.gives_the_code_of(&entry, setup).await);
        let (temporary, _) = api.new_temporary(otp(setup)).await;
        assert!(api.gives_the_code_of(&temporary, setup).await);
        assert_eq!(
            api.call("DELETE", &temporary.path, Value::Null).await.0,
            204
        );
    }
}

#[tokio::test]
async fn what_is_not_supported_is_refused_without_repeating_it() {
    let api = Api::new().await;
    let refused = [
        ("hunter2!", "isn't a valid setup key"),
        ("", "isn't a valid setup key"),
        (
            "otpauth://hotp/a?secret=JBSWY3DPEHPK3PXP&counter=0",
            "counter-based",
        ),
        (
            "otpauth-migration://offline?data=JBSWY3DPEHPK3PXP",
            "Google Authenticator",
        ),
        ("steam://JBSWY3DPEHPK3PXP", "Steam"),
        (
            "otpauth://totp/a?secret=JBSWY3DPEHPK3PXP&digits=9",
            "6 to 8 digits",
        ),
    ];
    for (entered, says) in refused {
        for (path, body) in [
            ("/api/entries", named("github", true, otp(entered))),
            ("/api/temporary", json!({ "fields": otp(entered) })),
        ] {
            let (status, answer) = api.call("POST", path, body).await;
            let error = answer["error"].as_str().unwrap();
            assert_eq!(status, 400, "{error}");
            assert!(error.starts_with("otp ") && error.contains(says), "{error}");
            assert!(
                !error.contains("hunter2") && !error.contains(KEY),
                "{error}"
            );
        }
    }
    let nothing = json!([{ "name": "otp", "kind": "totp" }]);
    let (status, _) = api
        .call("POST", "/api/entries", named("github", true, nothing))
        .await;
    assert_eq!(status, 400);
    assert_eq!(api.store.rows().await.0, 0);
}

#[tokio::test]
async fn a_key_of_the_wrong_type_or_place_is_not_repeated() {
    let api = Api::new().await;
    let entry = api.new_entry("github", true, otp(KEY)).await;
    for fields in [
        json!([{ "name": "otp", "kind": "totp", "value": 23456723 }]),
        json!([{ "name": "otp", "kind": "totp", "value": 23456723.5 }]),
        json!([{ "name": "otp", "kind": "23456723" }]),
        json!(["23456723"]),
        json!("23456723"),
    ] {
        for (method, path, body) in [
            ("POST", "/api/entries", named("other", true, fields.clone())),
            ("PUT", &entry.path, named("github", true, fields.clone())),
            ("POST", "/api/temporary", json!({ "fields": fields })),
        ] {
            let (status, answer) = api.call(method, path, body).await;
            assert_eq!(status, 422, "{answer}");
            assert!(answer["error"].is_string());
            assert!(!answer.to_string().contains("23456723"), "{answer}");
        }
    }
}

#[tokio::test]
async fn an_edit_keeps_the_key_or_replaces_it() {
    let api = Api::new().await;
    let entry = api.new_entry("github", true, otp(KEY)).await;
    let unchanged = entry.changed_to("totp", None);
    assert_eq!(api.call("PUT", &entry.path, unchanged).await.0, 200);
    assert!(api.gives_the_code_of(&entry, KEY).await);
    let replaced = entry.changed_to("totp", Some(OTHER_KEY));
    assert_eq!(api.call("PUT", &entry.path, replaced).await.0, 200);
    assert!(api.gives_the_code_of(&entry, OTHER_KEY).await);
}

#[tokio::test]
async fn changing_the_kind_to_or_from_a_code_needs_a_new_value() {
    let api = Api::new().await;
    for (from, value, to, new_value) in [
        ("totp", KEY, "text", "bot"),
        ("totp", KEY, "secret", "hunter2"),
        ("text", OTHER_KEY, "totp", KEY),
        ("secret", OTHER_KEY, "totp", KEY),
    ] {
        let fields = json!([{ "name": "otp", "kind": from, "value": value }]);
        let entry = api.new_entry("github", true, fields).await;
        let id = entry.path.rsplit('/').next().unwrap();
        let stored = api.store.stored_body(id).await;

        let (status, refused) = api
            .call("PUT", &entry.path, entry.changed_to(to, None))
            .await;
        assert_eq!(status, 400, "{from} to {to}");
        assert!(!refused.to_string().contains(value));
        assert_eq!(api.store.stored_body(id).await, stored);

        let changed = entry.changed_to(to, Some(new_value));
        assert_eq!(api.call("PUT", &entry.path, changed).await.0, 200);
        assert!(!api.store.stored_body(id).await.to_string().contains(value));
        if to == "totp" {
            assert!(api.gives_the_code_of(&entry, new_value).await);
        } else {
            assert_eq!(
                api.get(&entry.field).await,
                (200, json!({ "value": new_value }))
            );
        }
        assert_eq!(api.call("DELETE", &entry.path, Value::Null).await.0, 204);
    }

    let entry = api.new_entry("github", true, otp(KEY)).await;
    let as_file = entry.changed_to("file", None);
    assert_eq!(api.call("PUT", &entry.path, as_file).await.0, 400);
}

#[tokio::test]
async fn keeping_a_temporary_one_keeps_its_codes() {
    let api = Api::new().await;
    let link = format!("otpauth://totp/a?secret={KEY}&algorithm=SHA256&digits=7&period=45");
    let (temporary, _) = api.new_temporary(otp(&link)).await;
    let keep = format!("{}/keep", temporary.path);
    let (status, kept) = api.call("POST", &keep, json!({ "name": "kept" })).await;
    assert_eq!(status, 201, "{kept}");
    assert!(
        api.gives_the_code_of(&Saved::of("entries", &kept), &link)
            .await
    );
}

#[tokio::test]
async fn another_users_personal_code_is_not_there() {
    let api = Api::new().await;
    let mine = api.new_entry("mine", false, otp(KEY)).await;
    let read = api
        .api
        .call(OTHER_USER, "GET", &mine.field, Value::Null)
        .await;
    assert_eq!(read.0, 404);
    let shared = api.new_entry("ours", true, otp(KEY)).await;
    let read = api
        .api
        .call(OTHER_USER, "GET", &shared.field, Value::Null)
        .await;
    assert_eq!(read.0, 200);
}

#[tokio::test]
async fn no_answer_has_the_key_and_the_lists_say_only_the_kind() {
    let api = Api::new().await;
    let body = named("github", true, otp(KEY));
    let (_, created) = api.call("POST", "/api/entries", body).await;
    let entry = Saved::of("entries", &created);
    let (temporary, name) = api.new_temporary(otp(KEY)).await;
    let changed = api
        .call("PUT", &entry.path, entry.changed_to("totp", Some(KEY)))
        .await;
    let (_, entries) = api.get("/api/entries").await;
    let (_, temporaries) = api.get("/api/temporary").await;
    let (_, for_packages) = api
        .api
        .call(PACKAGE, "GET", "/api/v1/entries", Value::Null)
        .await;
    assert_eq!(
        for_packages[0]["fields"],
        json!([{ "name": "otp", "kind": "totp" }])
    );
    assert_eq!(
        entries[0]["fields"][0],
        json!({ "id": entry.field_id, "name": "otp", "kind": "totp" })
    );
    assert_eq!(
        temporaries[0]["fields"][0],
        json!({ "id": temporary.field_id, "name": "otp", "kind": "totp" })
    );
    let stored = api.store_for_a_while(PACKAGE, KEY).await;
    assert_eq!(stored.0, 201);
    let mut answers = vec![created, changed.1, entries, temporaries, stored.1];
    for path in [
        entry.field.clone(),
        temporary.field,
        "/api/v1/entries".into(),
        "/api/v1/entries/github".into(),
        "/api/v1/entries/github/otp".into(),
        format!("/api/v1/entries/{name}"),
        format!("/api/v1/entries/{name}/otp"),
    ] {
        answers.push(api.get(&path).await.1);
        answers.push(api.api.call(PACKAGE, "GET", &path, Value::Null).await.1);
    }
    for shown in ["github", &name] {
        answers.push(
            api.call("POST", "/api/show", json!({ "entry": shown }))
                .await
                .1,
        );
    }
    let keep = format!("{}/keep", temporary.path);
    answers.push(api.call("POST", &keep, json!({ "name": "kept" })).await.1);
    for answer in answers {
        assert!(!answer.to_string().contains(KEY), "{answer}");
    }
}

#[tokio::test]
async fn whoever_can_read_an_entry_by_name_reads_its_current_code() {
    let api = Api::new().await;
    let link = format!("otpauth://totp/a?secret={KEY}&algorithm=SHA512&digits=8&period=60");
    api.new_entry("github", true, otp(KEY)).await;
    api.new_entry("github", false, otp(OTHER_KEY)).await;
    api.new_entry("mine", false, otp(OTHER_KEY)).await;
    let (_, temporary) = api.new_temporary(otp(&link)).await;

    for caller in [USER, TOKEN_OF_USER] {
        assert!(api.reads_the_code_of(caller, "github", OTHER_KEY).await);
        assert!(api.reads_the_code_of(caller, "mine", OTHER_KEY).await);
        assert!(api.reads_the_code_of(caller, &temporary, &link).await);
    }
    for caller in [OTHER_USER, PACKAGE, MADE_FOR_USER] {
        assert!(api.reads_the_code_of(caller, "github", KEY).await);
        assert!(api.reads_the_code_of(caller, &temporary, &link).await);
        for path in ["/api/v1/entries/mine", "/api/v1/entries/mine/otp"] {
            let (status, answer) = api.api.call(caller, "GET", path, Value::Null).await;
            assert_eq!(status, 404, "{answer}");
        }
    }
    for path in ["/api/v1/entries/github", "/api/v1/entries/github/otp"] {
        assert_eq!(api.api.call(&[], "GET", path, Value::Null).await.0, 401);
    }
}

#[tokio::test]
async fn packages_store_a_key_for_a_while_and_read_its_codes() {
    let api = Api::new().await;
    let link = format!("otpauth://totp/a?secret={KEY}&digits=7&period=45");
    for caller in [USER, PACKAGE, MADE_FOR_USER] {
        for setup in ["jbsw y3dp-ehpk 3pxp\n", &link] {
            let (status, created) = api.store_for_a_while(caller, setup).await;
            assert_eq!(status, 201, "{created}");
            assert_eq!(created.as_object().unwrap().len(), 2);
            let name = created["name"].as_str().unwrap();
            assert!(api.reads_the_code_of(caller, name, setup).await);
        }
        for refused in [format!("steam://{KEY}"), format!("{KEY}!")] {
            let (status, answer) = api.store_for_a_while(caller, &refused).await;
            assert_eq!(status, 400);
            assert!(answer["error"].as_str().unwrap().starts_with("otp "));
            assert!(!answer.to_string().contains(KEY), "{answer}");
        }
    }
}

#[tokio::test]
async fn the_chat_is_told_the_kind_and_reads_the_code_like_the_page() {
    let api = Api::new().await;
    api.new_entry("github", true, otp(KEY)).await;
    let (_, temporary) = api.new_temporary(otp(KEY)).await;
    for (name, collection) in [("github", "entries"), (&temporary, "temporary")] {
        let params = json!({ "entry": name, "field": "otp" });
        let (status, shown) = api.call("POST", "/api/show", params).await;
        assert_eq!(status, 200);
        let saved = Saved::of(collection, &shown);
        assert_eq!(
            shown["fields"],
            json!([{ "id": saved.field_id, "name": "otp", "kind": "totp" }])
        );
        assert!(api.gives_the_code_of(&saved, KEY).await);
    }
}

#[tokio::test]
async fn only_the_vaults_own_page_gets_the_setup_key() {
    let api = Api::new().await;
    let entry = api
        .new_entry("github", true, otp("jbsw y3dp-ehpk 3pxp"))
        .await;
    let (temporary, _) = api.new_temporary(otp(KEY)).await;
    for saved in [entry, temporary] {
        let read = api.get(&saved.setup_key).await;
        assert_eq!(read, (200, json!({ "setup_key": KEY })));
        for caller in [
            TOKEN_OF_USER,
            PACKAGE,
            OTHER_PACKAGES_PAGE,
            OWN_BACKEND,
            MADE_FOR_USER,
            MADE_FOR_USER_BY_OWN_BACKEND,
            &[],
        ] {
            let (status, refused) = api
                .api
                .call(caller, "GET", &saved.setup_key, Value::Null)
                .await;
            assert_eq!(status, 403, "{caller:?}");
            assert!(!refused.to_string().contains(KEY));
        }
    }
}

#[tokio::test]
async fn the_setup_key_of_what_has_none_or_is_someone_elses_is_not_there() {
    let api = Api::new().await;
    let mine = api.new_entry("mine", false, otp(KEY)).await;
    let read = api
        .api
        .call(OTHER_USER, "GET", &mine.setup_key, Value::Null)
        .await;
    assert_eq!(read, (404, json!({ "error": "not found" })));
    let password = json!([{ "name": "password", "kind": "secret", "value": "hunter2" }]);
    let password = api.new_entry("login", true, password).await;
    let read = api.get(&password.setup_key).await;
    assert_eq!(read, (404, json!({ "error": "password has no setup key" })));
}
