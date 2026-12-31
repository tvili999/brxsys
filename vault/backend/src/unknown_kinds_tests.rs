use std::sync::Arc;

use serde_json::{Value, json};
use tempfile::TempDir;

use crate::{
    entries, folders_api, show, store::Store, temporary_api, test_api::TestApi, user::User, v1,
};

type Caller = &'static [(&'static str, &'static str)];

const USER: Caller = &[("x-brxsys-user", "1"), ("x-brxsys-source-pkg", "vault")];
const PACKAGE: Caller = &[("x-brxsys-source-pkg", "environment-incus")];

const HIDDEN: &str = "only-a-newer-vault-understands-this";

fn hologram() -> Value {
    json!({
        "id": "from-the-future",
        "name": "badge",
        "kind": "hologram",
        "value": { "depth": 3, "seed": HIDDEN },
        "file": [HIDDEN],
    })
}

fn login() -> Value {
    json!([
        { "name": "username", "kind": "text", "value": "bot" },
        { "name": "password", "kind": "secret", "value": "hunter2" },
        { "name": "key", "kind": "file", "file": { "name": "id", "content": "YSBrZXk=" } },
    ])
}

struct Api {
    api: TestApi,
    store: Arc<Store>,
    dir: TempDir,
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
            dir,
        }
    }

    async fn call(&self, method: &str, path: &str, body: Value) -> (u16, Value) {
        self.api.call(USER, method, path, body).await
    }

    async fn get(&self, path: &str) -> (u16, Value) {
        self.call("GET", path, Value::Null).await
    }

    async fn read(&self, path: &str) -> (u16, Value) {
        self.api.call(PACKAGE, "GET", path, Value::Null).await
    }

    async fn new_entry(&self, name: &str) -> String {
        let entry = json!({ "name": name, "shared": true, "fields": login() });
        let (status, saved) = self.call("POST", "/api/entries", entry).await;
        assert_eq!(status, 201, "{saved}");
        saved["id"].as_str().unwrap().to_owned()
    }

    async fn entry_with_a_hologram(&self, name: &str) -> (String, Value) {
        let id = self.new_entry(name).await;
        let mut body = self.store.stored_body(&id).await;
        body["fields"].as_array_mut().unwrap().push(hologram());
        self.store.replace_body(&id, &body).await;
        (id, body)
    }

    async fn temporary_with_a_hologram(&self) -> (String, String, Value) {
        let (status, created) = self
            .call("POST", "/api/temporary", json!({ "fields": login() }))
            .await;
        assert_eq!(status, 201, "{created}");
        let name = created["name"].as_str().unwrap().to_owned();
        let id = self.store.temporary.find(&name).await.unwrap().id;
        let mut body = self.store.temporary.stored_body(&id).await;
        body["fields"].as_array_mut().unwrap().push(hologram());
        self.store.temporary.replace_body(&id, &body).await;
        (id, name, body)
    }
}

fn is_refused_as_unsupported((status, answer): &(u16, Value)) -> bool {
    let error = answer["error"].as_str().unwrap_or_default();
    *status == 409 && error.starts_with("badge is a kind of field this version of the vault")
}

#[tokio::test]
async fn the_lists_have_every_entry_and_say_which_field_is_unknown() {
    let api = Api::new().await;
    api.entry_with_a_hologram("future").await;
    api.new_entry("ordinary").await;
    api.temporary_with_a_hologram().await;

    let unknown = json!({ "id": "from-the-future", "name": "badge", "kind": "unknown" });
    let (status, listed) = api.get("/api/entries").await;
    assert_eq!(status, 200);
    assert_eq!(listed[0]["name"], "future");
    assert_eq!(listed[0]["fields"][0]["value"], "bot");
    assert_eq!(listed[0]["fields"][3], unknown);
    assert_eq!(listed[1]["name"], "ordinary");
    let (status, temporary) = api.get("/api/temporary").await;
    assert_eq!(status, 200);
    assert_eq!(temporary[0]["fields"][3], unknown);

    let (status, for_packages) = api.read("/api/v1/entries").await;
    assert_eq!(status, 200);
    assert_eq!(
        for_packages[0]["fields"][3],
        json!({ "name": "badge", "kind": "unknown" })
    );
    assert_eq!(for_packages[1]["name"], "ordinary");
    for list in [listed, temporary, for_packages] {
        assert!(!list.to_string().contains(HIDDEN));
    }
}

#[tokio::test]
async fn reading_leaves_the_field_out_and_reading_it_alone_says_why_not() {
    let api = Api::new().await;
    let (id, _) = api.entry_with_a_hologram("future").await;
    let (temporary_id, temporary_name, _) = api.temporary_with_a_hologram().await;

    for (name, page) in [
        ("future", format!("/api/entries/{id}")),
        (&temporary_name, format!("/api/temporary/{temporary_id}")),
    ] {
        let entry = format!("/api/v1/entries/{name}");
        let (status, read) = api.read(&entry).await;
        assert_eq!(status, 200);
        assert_eq!(
            read["fields"],
            json!({
                "username": "bot",
                "password": "hunter2",
                "key": { "file": "id", "type": "application/octet-stream", "size": 5 },
            })
        );
        let password = api.read(&format!("{entry}/password")).await;
        assert_eq!(password, (200, json!("hunter2")));
        assert_eq!(
            api.read(&format!("{entry}/key")).await,
            (200, json!("a key"))
        );

        for refused in [
            api.read(&format!("{entry}/badge")).await,
            api.get(&format!("{page}/fields/from-the-future")).await,
        ] {
            assert!(is_refused_as_unsupported(&refused), "{refused:?}");
        }
    }
}

#[tokio::test]
async fn the_chat_shows_the_entry_with_the_field_as_unknown() {
    let api = Api::new().await;
    api.entry_with_a_hologram("future").await;
    let (_, temporary, _) = api.temporary_with_a_hologram().await;
    for name in ["future", &temporary] {
        let (status, shown) = api
            .call("POST", "/api/show", json!({ "entry": name }))
            .await;
        assert_eq!(status, 200);
        assert_eq!(shown["fields"][0]["value"], "bot");
        assert_eq!(shown["fields"][3]["kind"], "unknown");
        assert!(!shown.to_string().contains(HIDDEN));
    }
}

#[tokio::test]
async fn an_edit_is_refused_and_leaves_the_stored_field_as_it_was() {
    let api = Api::new().await;
    let (id, stored) = api.entry_with_a_hologram("future").await;
    let path = format!("/api/entries/{id}");
    let (_, listed) = api.get("/api/entries").await;
    let without = login();
    let as_listed = listed[0]["fields"].clone();
    let as_text =
        json!([{ "id": "from-the-future", "name": "badge", "kind": "text", "value": "x" }]);
    for fields in [without, as_listed, as_text] {
        let edit = json!({ "name": "renamed", "shared": true, "fields": fields });
        let refused = api.call("PUT", &path, edit).await;
        assert!(is_refused_as_unsupported(&refused), "{refused:?}");
    }
    assert_eq!(api.store.stored_body(&id).await, stored);
    assert_eq!(api.get("/api/entries").await.1, listed);
    assert_eq!(api.store.rows().await, (1, 1));
}

#[tokio::test]
async fn keeping_a_temporary_one_is_refused_and_leaves_it_there() {
    let api = Api::new().await;
    let (id, name, stored) = api.temporary_with_a_hologram().await;
    let keep = format!("/api/temporary/{id}/keep");
    let refused = api.call("POST", &keep, json!({ "name": "kept" })).await;
    assert!(is_refused_as_unsupported(&refused), "{refused:?}");
    assert_eq!(api.store.temporary.stored_body(&id).await, stored);
    assert_eq!(api.store.rows().await, (0, 0));
    assert_eq!(api.read(&format!("/api/v1/entries/{name}")).await.0, 200);
}

#[tokio::test]
async fn it_moves_to_another_folder_with_the_field_as_it_was() {
    let api = Api::new().await;
    let (id, stored) = api.entry_with_a_hologram("future").await;
    let (_, folder) = api
        .call("POST", "/api/folders", json!({ "name": "Work" }))
        .await;
    let into = json!({ "ids": [id], "folder_id": folder["id"] });
    assert_eq!(api.call("POST", "/api/entries/move", into).await.0, 204);
    let (_, listed) = api.get("/api/entries").await;
    assert_eq!(listed[0]["folder_id"], folder["id"]);
    assert_eq!(api.store.stored_body(&id).await, stored);
}

#[tokio::test]
async fn it_can_be_deleted() {
    let api = Api::new().await;
    let (id, _) = api.entry_with_a_hologram("future").await;
    let (temporary, _, _) = api.temporary_with_a_hologram().await;
    for path in [
        format!("/api/entries/{id}"),
        format!("/api/temporary/{temporary}"),
    ] {
        assert_eq!(api.call("DELETE", &path, Value::Null).await.0, 204);
    }
    assert_eq!(api.store.rows().await, (0, 0));
    assert_eq!(api.store.temporary.rows().await, (0, 0));
}

#[tokio::test]
async fn a_start_deletes_left_over_files_but_none_that_an_unknown_field_mentions() {
    let api = Api::new().await;
    let left_over = api.new_entry("left-over").await;
    let mentioned = api.new_entry("mentioned").await;
    let (future, mut body) = api.entry_with_a_hologram("future").await;
    let file_of = |body: &Value| body["fields"][2]["file"]["id"].clone();
    let mentioned_file = file_of(&api.store.stored_body(&mentioned).await);
    body["fields"][3]["layers"] = json!([{ "stored_in": mentioned_file }]);
    api.store.replace_body(&future, &body).await;
    let no_fields = json!({ "description": "", "fields": [] });
    api.store.replace_body(&left_over, &no_fields).await;
    api.store.replace_body(&mentioned, &no_fields).await;
    assert_eq!(api.store.rows().await, (3, 3));

    let restarted = Store::open(api.dir.path()).await.unwrap();
    assert_eq!(restarted.rows().await, (3, 2));
    let entry = restarted.get(User(1), &future).await.unwrap();
    let key = entry.body.fields[2].file.as_ref().unwrap();
    assert_eq!(restarted.file(key).await.unwrap(), b"a key");
}

#[tokio::test]
async fn kinds_this_version_does_not_know_cannot_be_saved() {
    let api = Api::new().await;
    for kind in ["totp", "unknown", "hologram"] {
        let fields = json!([{ "name": "otp", "kind": kind, "value": "hunter2" }]);
        let entry = json!({ "name": "github", "shared": true, "fields": fields });
        for (path, body) in [
            ("/api/entries", entry),
            ("/api/temporary", json!({ "fields": fields })),
            ("/api/v1/temporary", json!({ "fields": fields })),
        ] {
            let (status, answer) = api.call("POST", path, body).await;
            assert!([400, 422].contains(&status), "{path}: {status}");
            let error = answer["error"].as_str().unwrap();
            assert!(!error.contains("hunter2"), "{error}");
        }
    }
    let id = api.new_entry("ordinary").await;
    let stored = api.store.stored_body(&id).await;
    let password = stored["fields"][1]["id"].clone();
    let fields = json!([{ "id": password, "name": "password", "kind": "totp" }]);
    let edit = json!({ "name": "ordinary", "shared": true, "fields": fields });
    let (status, _) = api.call("PUT", &format!("/api/entries/{id}"), edit).await;
    assert_eq!(status, 422);
    assert_eq!(api.store.stored_body(&id).await, stored);
    assert_eq!(api.store.rows().await.0, 1);
    assert_eq!(api.store.temporary.rows().await.0, 0);
}
