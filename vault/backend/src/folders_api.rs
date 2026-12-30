use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    routing::{get, patch},
};
use serde::Deserialize;

use crate::{AppState, entries::store, error::ApiError, folders::Folder, patch::Patch, user::User};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/folders", get(list).post(create))
        .route("/folders/{id}", patch(change).delete(delete))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewFolder {
    name: String,
    #[serde(default)]
    parent_id: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FolderChange {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    parent_id: Patch<i64>,
}

async fn list(State(state): State<AppState>, _: User) -> Result<Json<Vec<Folder>>, ApiError> {
    Ok(Json(store(&state)?.folders.list().await?))
}

async fn create(
    State(state): State<AppState>,
    user: User,
    input: Result<Json<NewFolder>, JsonRejection>,
) -> Result<(StatusCode, Json<Folder>), ApiError> {
    let Json(input) = input?;
    let folders = &store(&state)?.folders;
    let folder = folders.create(&input.name, input.parent_id).await?;
    tracing::info!(user = user.0, folder = folder.id, "created a folder");
    Ok((StatusCode::CREATED, Json(folder)))
}

async fn change(
    State(state): State<AppState>,
    user: User,
    Path(id): Path<i64>,
    input: Result<Json<FolderChange>, JsonRejection>,
) -> Result<Json<Folder>, ApiError> {
    let Json(input) = input?;
    let folders = &store(&state)?.folders;
    let folder = folders
        .change(id, input.name.as_deref(), input.parent_id)
        .await?;
    tracing::info!(user = user.0, folder = id, "changed a folder");
    Ok(Json(folder))
}

async fn delete(
    State(state): State<AppState>,
    user: User,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    store(&state)?.folders.delete_moving_contents_up(id).await?;
    tracing::info!(user = user.0, folder = id, "deleted a folder");
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::{Value, json};

    use super::*;
    use crate::{entries, store::Store, test_api::TestApi, v1};

    type Caller = &'static [(&'static str, &'static str)];

    const USER: Caller = &[("x-brxsys-user", "1"), ("x-brxsys-source-pkg", "vault")];
    const OTHER: Caller = &[("x-brxsys-user", "2")];
    const PACKAGE: Caller = &[("x-brxsys-source-pkg", "environment-incus")];
    const VM_FOR_USER: Caller = &[
        ("x-brxsys-user", "1"),
        ("x-brxsys-source-pkg", "environment-incus"),
        ("x-brxsys-for-user", "1"),
    ];

    const LONG_AGO: &str = "2026-01-01 00:00:00";

    struct Api {
        api: TestApi,
        store: Arc<Store>,
        _dir: tempfile::TempDir,
    }

    impl Api {
        async fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let store = Arc::new(Store::open(dir.path()).await.unwrap());
            Self {
                api: TestApi::new(
                    router().merge(entries::router()).merge(v1::router()),
                    store.clone(),
                ),
                store,
                _dir: dir,
            }
        }

        async fn call(&self, method: &str, path: &str, body: Value) -> (u16, Value) {
            self.api.call(USER, method, path, body).await
        }

        async fn folder(&self, name: &str, parent: Option<i64>) -> i64 {
            let body = json!({ "name": name, "parent_id": parent });
            let (status, folder) = self.call("POST", "/api/folders", body).await;
            assert_eq!(status, 201, "{folder}");
            folder["id"].as_i64().unwrap()
        }

        async fn change(&self, id: i64, body: Value) -> (u16, Value) {
            self.call("PATCH", &format!("/api/folders/{id}"), body)
                .await
        }

        async fn delete(&self, id: i64) -> (u16, Value) {
            self.call("DELETE", &format!("/api/folders/{id}"), Value::Null)
                .await
        }

        async fn move_all(&self, ids: &[&str], folder: Value) -> (u16, Value) {
            let body = json!({ "ids": ids, "folder_id": folder });
            self.call("POST", "/api/entries/move", body).await
        }

        async fn save(
            &self,
            caller: Caller,
            id: Option<&str>,
            name: &str,
            extra: Value,
        ) -> (u16, Value) {
            let mut body = json!({
                "name": name,
                "shared": true,
                "description": "A login",
                "fields": [{ "name": "user", "kind": "text", "value": "bot" }],
            });
            let extra = extra.as_object().unwrap().clone();
            body.as_object_mut().unwrap().extend(extra);
            match id {
                Some(id) => {
                    let known = self.entry(caller, name).await;
                    body["fields"][0]["id"] = known["fields"][0]["id"].clone();
                    let path = format!("/api/entries/{id}");
                    self.api.call(caller, "PUT", &path, body).await
                }
                None => self.api.call(caller, "POST", "/api/entries", body).await,
            }
        }

        async fn new_entry(&self, caller: Caller, name: &str, extra: Value) -> String {
            let (status, entry) = self.save(caller, None, name, extra).await;
            assert_eq!(status, 201, "{entry}");
            entry["id"].as_str().unwrap().to_owned()
        }

        async fn entry(&self, caller: Caller, name: &str) -> Value {
            let (_, list) = self
                .api
                .call(caller, "GET", "/api/entries", Value::Null)
                .await;
            let entries = list.as_array().unwrap();
            let found = entries.iter().find(|entry| entry["name"] == name);
            found.cloned().unwrap_or_default()
        }

        async fn tree(&self) -> Value {
            self.call("GET", "/api/folders", Value::Null).await.1
        }
    }

    #[tokio::test]
    async fn every_user_sees_and_changes_the_same_tree() {
        let api = Api::new().await;
        let work = api.folder("  Work ", None).await;
        let staging = api.folder("Staging", Some(work)).await;

        let (_, seen) = api
            .api
            .call(OTHER, "GET", "/api/folders", Value::Null)
            .await;
        assert_eq!(
            seen,
            json!([
                { "id": work, "parent_id": null, "name": "Work" },
                { "id": staging, "parent_id": work, "name": "Staging" },
            ])
        );
        let path = format!("/api/folders/{staging}");
        let moved = json!({ "name": "Test", "parent_id": null });
        assert_eq!(api.api.call(OTHER, "PATCH", &path, moved).await.0, 200);
        assert_eq!(
            api.tree().await[1],
            json!({ "id": staging, "parent_id": null, "name": "Test" })
        );
    }

    #[tokio::test]
    async fn only_a_user_in_person_reaches_the_tree() {
        let api = Api::new().await;
        let id = api.folder("Work", None).await;
        let one = format!("/api/folders/{id}");
        for (caller, refused) in [(PACKAGE, 401), (VM_FOR_USER, 403), (&[], 401)] {
            for (method, path, body) in [
                ("GET", "/api/folders", Value::Null),
                ("POST", "/api/folders", json!({ "name": "x" })),
                ("PATCH", one.as_str(), json!({ "name": "x" })),
                ("DELETE", one.as_str(), Value::Null),
            ] {
                let (status, _) = api.api.call(caller, method, path, body).await;
                assert_eq!(status, refused, "{method} {path}");
            }
        }
        assert_eq!(api.tree().await[0]["name"], "Work");
    }

    #[tokio::test]
    async fn names_are_checked() {
        let api = Api::new().await;
        let longest = "é".repeat(64);
        let id = api.folder(&longest, None).await;
        for name in [
            "",
            "  ",
            "a/b",
            "a\nb",
            "a\u{2028}b",
            "a\u{200b}b",
            &"é".repeat(65),
        ] {
            let new = api
                .call("POST", "/api/folders", json!({ "name": name }))
                .await;
            assert_eq!(new.0, 400, "{name:?}");
            let renamed = api.change(id, json!({ "name": name })).await;
            assert_eq!(renamed.0, 400, "{name:?}");
        }
        assert_eq!(api.tree().await.as_array().unwrap().len(), 1);
        assert_eq!(api.tree().await[0]["name"], longest);
    }

    #[tokio::test]
    async fn names_are_unique_among_siblings_whatever_their_case() {
        let api = Api::new().await;
        let work = api.folder("Ügyek", None).await;
        let home = api.folder("Home", None).await;
        let inner = api.folder("ügyek", Some(work)).await;

        let same = json!({ "name": "üGYEK" });
        let (status, error) = api.call("POST", "/api/folders", same.clone()).await;
        assert_eq!(status, 409);
        assert!(error["error"].as_str().unwrap().contains("Ügyek"));
        assert_eq!(api.change(home, same.clone()).await.0, 409);
        assert_eq!(api.change(inner, json!({ "parent_id": null })).await.0, 409);
        assert_eq!(api.change(work, same).await.0, 200);
        let both = json!({ "name": "Other", "parent_id": null });
        assert_eq!(api.change(inner, both).await.0, 200);
    }

    #[tokio::test]
    async fn a_folder_never_ends_up_inside_itself() {
        let api = Api::new().await;
        let a = api.folder("a", None).await;
        let b = api.folder("b", Some(a)).await;
        let c = api.folder("c", Some(b)).await;
        let before = api.tree().await;
        for target in [a, b, c] {
            assert_eq!(api.change(a, json!({ "parent_id": target })).await.0, 400);
        }
        assert_eq!(api.tree().await, before);
        assert_eq!(api.change(c, json!({ "parent_id": a })).await.0, 200);
        assert_eq!(api.change(b, json!({ "parent_id": c })).await.0, 200);
    }

    #[tokio::test]
    async fn moves_at_the_same_time_make_no_cycle() {
        let api = Api::new().await;
        for round in 0..20 {
            let a = api.folder(&format!("a{round}"), None).await;
            let b = api.folder(&format!("b{round}"), None).await;
            let (one, other) = tokio::join!(
                api.change(a, json!({ "parent_id": b })),
                api.change(b, json!({ "parent_id": a })),
            );
            let mut statuses = [one.0, other.0];
            statuses.sort();
            assert_eq!(statuses, [200, 400]);
        }
    }

    #[tokio::test]
    async fn a_folder_that_is_gone_is_said_to_be() {
        let api = Api::new().await;
        let id = api.folder("Work", None).await;
        assert_eq!(api.delete(id).await.0, 204);
        assert_eq!(api.delete(id).await.0, 404);
        assert_eq!(api.change(id, json!({ "name": "x" })).await.0, 404);
        let into = json!({ "name": "x", "parent_id": id });
        assert_eq!(api.call("POST", "/api/folders", into).await.0, 400);
        assert_ne!(api.folder("Work", None).await, id);
    }

    #[tokio::test]
    async fn deleting_moves_subfolders_up_unless_a_name_clashes() {
        let api = Api::new().await;
        let work = api.folder("Work", None).await;
        let old = api.folder("Old", Some(work)).await;
        let same_as_its_parent = api.folder("old", Some(old)).await;
        let staging = api.folder("STAGING", Some(old)).await;
        let clashing = api.folder("Staging", Some(work)).await;

        let before = api.tree().await;
        let (status, error) = api.delete(old).await;
        assert_eq!(status, 409);
        assert!(error["error"].as_str().unwrap().contains("STAGING"));
        assert_eq!(api.tree().await, before);

        assert_eq!(api.delete(clashing).await.0, 204);
        assert_eq!(api.delete(old).await.0, 204);
        assert_eq!(
            api.tree().await,
            json!([
                { "id": work, "parent_id": null, "name": "Work" },
                { "id": same_as_its_parent, "parent_id": work, "name": "old" },
                { "id": staging, "parent_id": work, "name": "STAGING" },
            ])
        );
    }

    #[tokio::test]
    async fn a_save_without_the_folder_keeps_it() {
        let api = Api::new().await;
        let work = api.folder("Work", None).await;
        let id = api
            .new_entry(USER, "github", json!({ "folder_id": work }))
            .await;
        for (extra, folder) in [
            (json!({ "description": "Changed" }), json!(work)),
            (json!({ "folder_id": null }), Value::Null),
            (json!({}), Value::Null),
            (json!({ "folder_id": work }), json!(work)),
        ] {
            let (status, saved) = api.save(USER, Some(&id), "github", extra).await;
            assert_eq!(status, 200, "{saved}");
            assert_eq!(saved["folder_id"], folder);
            assert_eq!(api.entry(OTHER, "github").await["folder_id"], folder);
        }
        let gone = json!({ "folder_id": work + 1, "description": "Lost" });
        assert_eq!(
            api.save(USER, Some(&id), "github", gone.clone()).await.0,
            400
        );
        assert_eq!(api.save(USER, None, "gitlab", gone).await.0, 400);
        let kept = api.entry(USER, "github").await;
        assert_eq!(kept["folder_id"], work);
        assert_eq!(kept["description"], "A login");
        assert_eq!(api.store.rows().await.0, 1);
    }

    #[tokio::test]
    async fn only_a_change_of_the_secret_itself_updates_its_time() {
        let api = Api::new().await;
        let work = api.folder("Work", None).await;
        let id = api.new_entry(USER, "github", json!({})).await;
        api.store.pretend_all_were_updated_long_ago().await;

        let moved = json!({ "folder_id": work });
        let (_, saved) = api.save(USER, Some(&id), "github", moved).await;
        assert_eq!(
            (&saved["folder_id"], &saved["updated_at"]),
            (&json!(work), &json!(LONG_AGO))
        );
        api.change(work, json!({ "name": "Home" })).await;
        api.delete(work).await;
        let entry = api.entry(USER, "github").await;
        assert_eq!(entry["folder_id"], Value::Null);
        assert_eq!(entry["updated_at"], LONG_AGO);

        let changed = json!({ "description": "Changed" });
        let (_, saved) = api.save(USER, Some(&id), "github", changed).await;
        assert_ne!(saved["updated_at"], LONG_AGO);
    }

    #[tokio::test]
    async fn deleting_moves_every_secret_up_and_tells_nobody_of_a_personal_one() {
        let api = Api::new().await;
        let work = api.folder("Work", None).await;
        let staging = api.folder("Staging", Some(work)).await;
        let inside = json!({ "folder_id": staging });
        api.new_entry(USER, "github", inside.clone()).await;
        let personal = json!({ "folder_id": staging, "shared": false });
        api.new_entry(OTHER, "diary", personal).await;

        assert_eq!(api.entry(USER, "diary").await, Value::Null);
        assert_eq!(api.delete(staging).await, (204, json!("")));
        assert_eq!(api.entry(USER, "github").await["folder_id"], work);
        assert_eq!(api.entry(OTHER, "diary").await["folder_id"], work);
        assert_eq!(api.delete(work).await, (204, json!("")));
        assert_eq!(api.entry(USER, "github").await["folder_id"], Value::Null);
        assert_eq!(api.entry(OTHER, "diary").await["folder_id"], Value::Null);
    }

    #[tokio::test]
    async fn moves_several_secrets_at_once() {
        let api = Api::new().await;
        let work = api.folder("Work", None).await;
        let staging = api.folder("Staging", Some(work)).await;
        let loose = api.new_entry(USER, "loose", json!({})).await;
        let inside = json!({ "folder_id": work, "shared": false });
        let personal = api.new_entry(USER, "personal", inside).await;
        api.new_entry(USER, "other", json!({})).await;
        api.store.pretend_all_were_updated_long_ago().await;

        let ids = [loose.as_str(), &personal, &loose];
        assert_eq!(api.move_all(&ids, json!(staging)).await.0, 204);
        for (name, folder) in [
            ("loose", json!(staging)),
            ("personal", json!(staging)),
            ("other", Value::Null),
        ] {
            let entry = api.entry(USER, name).await;
            assert_eq!(entry["folder_id"], folder, "{name}");
            assert_eq!(entry["updated_at"], LONG_AGO, "{name}");
        }
        assert_eq!(api.entry(USER, "loose").await["fields"][0]["value"], "bot");

        assert_eq!(api.move_all(&ids, Value::Null).await.0, 204);
        assert_eq!(api.entry(USER, "loose").await["folder_id"], Value::Null);
        assert_eq!(api.entry(USER, "personal").await["folder_id"], Value::Null);
    }

    #[tokio::test]
    async fn moves_nothing_when_one_is_missing_and_tells_nobody_of_a_personal_one() {
        let api = Api::new().await;
        let work = api.folder("Work", None).await;
        let loose = api.new_entry(USER, "loose", json!({})).await;
        let hidden = json!({ "shared": false });
        let diary = api.new_entry(OTHER, "diary", hidden).await;
        let deleted = api.new_entry(USER, "deleted", json!({})).await;
        let path = format!("/api/entries/{deleted}");
        assert_eq!(api.call("DELETE", &path, Value::Null).await.0, 204);

        let of_another_user = api.move_all(&[&loose, &diary], json!(work)).await;
        assert_eq!(of_another_user.0, 404);
        assert_eq!(
            of_another_user,
            api.move_all(&[&loose, &deleted], json!(work)).await
        );
        assert_eq!(
            of_another_user,
            api.move_all(&[&loose, "never-was"], json!(work)).await
        );
        assert_eq!(api.entry(USER, "loose").await["folder_id"], Value::Null);
        assert_eq!(api.entry(OTHER, "diary").await["folder_id"], Value::Null);
    }

    #[tokio::test]
    async fn moves_nothing_into_a_folder_that_is_gone() {
        let api = Api::new().await;
        let work = api.folder("Work", None).await;
        let gone = api.folder("Gone", None).await;
        let id = api
            .new_entry(USER, "github", json!({ "folder_id": work }))
            .await;
        assert_eq!(api.delete(gone).await.0, 204);

        let (status, error) = api.move_all(&[&id], json!(gone)).await;
        assert_eq!(status, 400);
        assert!(error["error"].as_str().unwrap().contains("folder"));
        assert_eq!(api.entry(USER, "github").await["folder_id"], work);
    }

    #[tokio::test]
    async fn a_move_says_what_and_where_to_and_is_made_by_a_user_in_person() {
        let api = Api::new().await;
        let work = api.folder("Work", None).await;
        let id = api
            .new_entry(USER, "github", json!({ "folder_id": work }))
            .await;
        for body in [
            json!({ "ids": [id] }),
            json!({ "ids": [], "folder_id": null }),
            json!({ "ids": id, "folder_id": null }),
            json!({ "folder_id": null }),
        ] {
            let (status, answer) = api.call("POST", "/api/entries/move", body).await;
            assert!([400, 422].contains(&status), "{status}");
            assert!(answer["error"].is_string(), "{answer}");
        }
        for (caller, refused) in [(PACKAGE, 401), (VM_FOR_USER, 403), (&[], 401)] {
            let body = json!({ "ids": [id], "folder_id": null });
            let answer = api.api.call(caller, "POST", "/api/entries/move", body);
            assert_eq!(answer.await.0, refused);
        }
        assert_eq!(api.entry(USER, "github").await["folder_id"], work);
    }

    #[tokio::test]
    async fn a_secret_in_a_folder_is_read_by_name_as_before() {
        let api = Api::new().await;
        let work = api.folder("Work", None).await;
        let staging = api.folder("Staging", Some(work)).await;
        api.new_entry(USER, "github", json!({ "folder_id": staging }))
            .await;
        api.new_entry(USER, "loose", json!({})).await;
        let hidden = json!({ "folder_id": staging, "shared": false });
        api.new_entry(OTHER, "diary", hidden).await;

        for caller in [USER, PACKAGE, VM_FOR_USER] {
            let read = |path: &'static str| api.api.call(caller, "GET", path, Value::Null);
            assert_eq!(
                read("/api/v1/entries").await.1,
                json!([
                    {
                        "name": "github",
                        "shared": true,
                        "folder": "Work/Staging",
                        "description": "A login",
                        "fields": [{ "name": "user", "kind": "text" }],
                    },
                    {
                        "name": "loose",
                        "shared": true,
                        "folder": null,
                        "description": "A login",
                        "fields": [{ "name": "user", "kind": "text" }],
                    },
                ])
            );
            assert_eq!(
                read("/api/v1/entries/github").await.1,
                json!({
                    "name": "github",
                    "shared": true,
                    "folder": "Work/Staging",
                    "description": "A login",
                    "fields": { "user": "bot" },
                })
            );
            assert_eq!(
                read("/api/v1/entries/github/user").await,
                (200, json!("bot"))
            );
            assert_eq!(read("/api/v1/entries/diary").await.0, 404);
        }
    }
}
