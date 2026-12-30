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
        .route("/folders/{id}", patch(change))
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::{Value, json};

    use super::*;
    use crate::{store::Store, test_api::TestApi};

    type Caller = &'static [(&'static str, &'static str)];

    const USER: Caller = &[("x-brxsys-user", "1"), ("x-brxsys-source-pkg", "vault")];
    const OTHER: Caller = &[("x-brxsys-user", "2")];
    const PACKAGE: Caller = &[("x-brxsys-source-pkg", "environment-incus")];
    const VM_FOR_USER: Caller = &[
        ("x-brxsys-user", "1"),
        ("x-brxsys-source-pkg", "environment-incus"),
        ("x-brxsys-for-user", "1"),
    ];

    struct Api {
        api: TestApi,
        _dir: tempfile::TempDir,
    }

    impl Api {
        async fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let store = Arc::new(Store::open(dir.path()).await.unwrap());
            Self {
                api: TestApi::new(router(), store),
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
}
