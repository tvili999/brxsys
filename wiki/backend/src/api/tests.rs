use axum::{
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode},
    response::Response,
};
use futures_util::StreamExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::{
    AppState,
    events::Events,
    search::{Providers, Search},
};

const ALICE: &[(&str, &str)] = &[("x-brxsys-user", "1"), ("x-brxsys-username", "alice")];
const BOB: &[(&str, &str)] = &[("x-brxsys-user", "2"), ("x-brxsys-username", "bob")];
/// The agent's session 7, for alice.
const SESSION: &[(&str, &str)] = &[
    ("x-brxsys-user", "1"),
    ("x-brxsys-username", "alice"),
    ("x-brxsys-source-pkg", "agent"),
    ("x-brxsys-session", "7"),
];
const PACKAGE: &[(&str, &str)] = &[("x-brxsys-source-pkg", "environment-incus")];

struct Api {
    app: axum::Router,
    state: AppState,
    dir: tempfile::TempDir,
}

impl Api {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState {
            db: crate::db::open(&dir.path().join("wiki.db")).await.unwrap(),
            events: Events::new(),
            data_dir: dir.path().to_path_buf().into(),
            search: Search::new(Providers::new(None)),
        };
        Self {
            app: super::router(state.clone()),
            state,
            dir,
        }
    }

    async fn raw(
        &self,
        who: &[(&str, &str)],
        method: Method,
        path: &str,
        headers: &[(&str, &str)],
        body: Body,
    ) -> Response {
        let mut request = Request::builder().method(method).uri(path);
        for (name, value) in who.iter().chain(headers) {
            request = request.header(*name, *value);
        }
        self.app
            .clone()
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap()
    }

    async fn call(
        &self,
        who: &[(&str, &str)],
        method: Method,
        path: &str,
        body: Value,
    ) -> (StatusCode, Value) {
        let body = if body.is_null() {
            Body::empty()
        } else {
            Body::from(body.to_string())
        };
        let json = [("content-type", "application/json")];
        let response = self.raw(who, method, path, &json, body).await;
        let status = response.status();
        let body = body_of(response).await;
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    /// The answer, after checking the call worked.
    async fn ok(&self, who: &[(&str, &str)], method: Method, path: &str, body: Value) -> Value {
        let (status, value) = self.call(who, method, path, body).await;
        assert!(status.is_success(), "{path}: {status} {value}");
        value
    }

    async fn get(&self, path: &str) -> Value {
        self.ok(ALICE, Method::GET, path, Value::Null).await
    }

    /// Alice's new page: its id.
    async fn page(&self, title: &str, parent: Option<i64>) -> i64 {
        let body = json!({ "title": title, "parent_id": parent });
        self.ok(ALICE, Method::POST, "/pages", body).await["id"]
            .as_i64()
            .unwrap()
    }

    async fn edit(&self, who: &[(&str, &str)], id: i64, body: Value) -> Value {
        self.ok(who, Method::PATCH, &format!("/pages/{id}"), body)
            .await
    }

    async fn move_to(&self, id: i64, body: Value) -> (StatusCode, Value) {
        self.call(ALICE, Method::POST, &format!("/pages/{id}/move"), body)
            .await
    }

    /// The tree as `title@depth`, in order.
    async fn tree(&self) -> Vec<String> {
        self.get("/tree").await["pages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|page| format!("{}@{}", page["title"].as_str().unwrap(), page["depth"]))
            .collect()
    }

    /// A page's versions, newest first, as `kind: summary`.
    async fn versions(&self, id: i64) -> Vec<String> {
        self.get(&format!("/pages/{id}/versions"))
            .await
            .as_array()
            .unwrap()
            .iter()
            .map(|v| {
                format!(
                    "{}: {}",
                    v["kind"].as_str().unwrap(),
                    v["summary"].as_str().unwrap()
                )
            })
            .collect()
    }

    /// Makes everything recorded so far older, as if this time had passed.
    async fn pass(&self, time: &str) {
        for older in [
            "UPDATE versions SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', updated_at, '-' || ?)",
            "UPDATE pages SET deleted_at = strftime('%Y-%m-%dT%H:%M:%fZ', deleted_at, '-' || ?)",
        ] {
            sqlx::query(older)
                .bind(time)
                .execute(&self.state.db)
                .await
                .unwrap();
        }
    }

    /// The names in the files dir: stored files and any temp files left behind.
    fn stored(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.dir.path().join("files"))
            .map(|entries| {
                entries
                    .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }
}

async fn body_of(response: Response) -> Vec<u8> {
    to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec()
}

#[tokio::test]
async fn a_change_needs_a_user_and_reading_a_caller() {
    let api = Api::new().await;
    let id = api.page("Home", None).await;
    let page = format!("/pages/{id}");
    for path in [
        "/tree",
        &page,
        &format!("{page}/threads"),
        "/deleted",
        "/events/stream",
        "/search?q=x",
        "/search/settings",
    ] {
        let response = api.raw(&[], Method::GET, path, &[], Body::empty()).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{path}");
    }

    // A package without a user reads, and changes nothing.
    api.ok(PACKAGE, Method::GET, &page, Value::Null).await;
    for (method, path, body) in [
        (Method::POST, "/pages".to_owned(), json!({ "title": "x" })),
        (
            Method::PATCH,
            page.clone(),
            json!({ "version": 1, "title": "x" }),
        ),
        (Method::POST, format!("{page}/move"), json!({ "index": 0 })),
        (Method::DELETE, page.clone(), Value::Null),
        (Method::POST, format!("{page}/restore"), Value::Null),
        (
            Method::POST,
            format!("{page}/threads"),
            json!({ "quote": "x", "body": "x" }),
        ),
        (
            Method::PUT,
            format!("{page}/anchors"),
            json!({ "version": 1, "anchors": [] }),
        ),
        (
            Method::POST,
            "/files?filename=a.txt".to_owned(),
            json!("text"),
        ),
    ] {
        let (status, _) = api.call(PACKAGE, method, &path, body).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
    }
    assert_eq!(api.versions(id).await, ["create: Created the page"]);
    assert!(api.stored().is_empty());
}

#[tokio::test]
async fn pages_nest_deep_and_keep_their_order() {
    let api = Api::new().await;
    let mut parent = None;
    for depth in 0..30 {
        parent = Some(api.page(&format!("p{depth}"), parent).await);
    }
    api.page("last", None).await;
    let first = json!({ "title": "first", "index": 0 });
    api.ok(ALICE, Method::POST, "/pages", first).await;

    let tree = api.tree().await;
    assert_eq!(tree.len(), 32);
    assert_eq!(tree[0], "first@0");
    assert_eq!(tree[1], "p0@0");
    assert_eq!(tree[30], "p29@29");
    assert_eq!(tree[31], "last@0");

    let deepest = api.get(&format!("/pages/{}", parent.unwrap())).await;
    let path = deepest["path"].as_array().unwrap();
    assert_eq!(path.len(), 29);
    assert_eq!(path[0]["title"], "p0");
    assert_eq!(path[28]["title"], "p28");
    let above = api.get(&format!("/pages/{}", path[28]["id"])).await;
    assert_eq!(above["subpages"][0]["title"], "p29");
}

#[tokio::test]
async fn bad_pages_are_refused() {
    let api = Api::new().await;
    let id = api.page("Home", None).await;
    let page = format!("/pages/{id}");
    for (method, path, body) in [
        (Method::POST, "/pages", json!({ "title": "  " })),
        (Method::POST, "/pages", json!({ "title": "a\nb" })),
        (Method::POST, "/pages", json!({ "title": "x".repeat(201) })),
        (Method::POST, "/pages", json!({ "content": "no title" })),
        (
            Method::POST,
            "/pages",
            json!({ "title": "x", "parent_id": 99 }),
        ),
        (
            Method::POST,
            "/pages",
            json!({ "title": "x", "parent": id }),
        ),
        // Without the version it's based on, or anything to change.
        (Method::PATCH, &page, json!({ "content": "x" })),
        (Method::PATCH, &page, json!({ "version": 1 })),
        (
            Method::PATCH,
            &page,
            json!({ "version": 1, "content": "x", "replacements": [] }),
        ),
        (
            Method::PATCH,
            &page,
            json!({ "version": 1, "content": "x".repeat(1_000_001) }),
        ),
        (
            Method::PATCH,
            &page,
            json!({ "version": 1, "replacements": [] }),
        ),
        (
            Method::POST,
            "/pages",
            json!({ "title": "x", "content": "a\0b" }),
        ),
        (
            Method::PATCH,
            &page,
            json!({ "version": 1, "content": "a\0b" }),
        ),
    ] {
        let (status, answer) = api.call(ALICE, method, path, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
        assert!(answer["error"].is_string(), "{answer}");
    }
    let (status, _) = api.call(ALICE, Method::GET, "/pages/99", Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(api.get(&page).await["version"], 1);
    assert_eq!(api.tree().await, ["Home@0"]);
}

/// Also those axum answers by itself, in plain text or without a body.
#[tokio::test]
async fn every_error_is_json() {
    let api = Api::new().await;
    let page = format!("/pages/{}", api.page("Home", None).await);
    let bad = StatusCode::BAD_REQUEST;
    for (method, path, expected) in [
        (Method::GET, "/pages/abc", bad),
        (Method::GET, "/pages/99999999999999999999999", bad),
        (Method::GET, "/files/abc", bad),
        (Method::GET, &format!("{page}/versions/x"), bad),
        (Method::GET, &format!("{page}/versions?limit=abc"), bad),
        (Method::GET, &format!("{page}/versions?before=abc"), bad),
        (Method::PUT, &page, StatusCode::METHOD_NOT_ALLOWED),
        (Method::GET, "/nope", StatusCode::NOT_FOUND),
    ] {
        let (status, answer) = api.call(ALICE, method, path, Value::Null).await;
        assert_eq!(status, expected, "{path}");
        assert!(answer["error"].is_string(), "{path}: {answer}");
    }
}

#[tokio::test]
async fn pages_move_to_a_parent_and_a_place() {
    let api = Api::new().await;
    let a = api.page("a", None).await;
    let b = api.page("b", None).await;
    let c = api.page("c", None).await;
    let a1 = api.page("a1", Some(a)).await;

    // Into a page, at the end and at a place.
    let (_, moved) = api.move_to(c, json!({ "parent_id": a })).await;
    assert_eq!(moved["position"], 1);
    assert_eq!(moved["path"][0]["title"], "a");
    api.move_to(b, json!({ "parent_id": a, "index": 1 })).await;
    assert_eq!(api.tree().await, ["a@0", "a1@1", "b@1", "c@1"]);
    // Among its siblings, the index not counting itself; past the end is the end.
    api.move_to(a1, json!({ "index": 1 })).await;
    assert_eq!(api.tree().await, ["a@0", "b@1", "a1@1", "c@1"]);
    api.move_to(b, json!({ "index": 99 })).await;
    assert_eq!(api.tree().await, ["a@0", "a1@1", "c@1", "b@1"]);
    // To the top.
    api.move_to(c, json!({ "parent_id": null, "index": 0 }))
        .await;
    assert_eq!(api.tree().await, ["c@0", "a@0", "a1@1", "b@1"]);

    assert_eq!(
        api.versions(c).await,
        [
            "move: Moved from “a” to the top",
            "move: Moved from the top to “a”",
            "create: Created the page"
        ]
    );
    // The others only shifted, and a move to where it is changes nothing.
    assert_eq!(api.versions(a).await.len(), 1);
    let before = api.get(&format!("/pages/{c}")).await;
    for to in [
        json!({ "index": 0 }),
        json!({}),
        json!({ "parent_id": null }),
    ] {
        let (status, after) = api.move_to(c, to).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(after, before);
    }
}

#[tokio::test]
async fn a_page_cant_move_into_itself_or_its_subpages() {
    let api = Api::new().await;
    let a = api.page("a", None).await;
    let b = api.page("b", Some(a)).await;
    let c = api.page("c", Some(b)).await;
    let gone = api.page("gone", None).await;
    api.ok(
        ALICE,
        Method::DELETE,
        &format!("/pages/{gone}"),
        Value::Null,
    )
    .await;

    for parent in [a, b, c, gone, 99] {
        let (status, answer) = api.move_to(a, json!({ "parent_id": parent })).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "into {parent}: {answer}");
    }
    assert_eq!(api.tree().await, ["a@0", "b@1", "c@2"]);
    assert_eq!(api.versions(a).await.len(), 1);
    // The other way round is fine.
    let (status, _) = api
        .move_to(c, json!({ "parent_id": null, "index": 0 }))
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = api.move_to(a, json!({ "parent_id": c })).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(api.tree().await, ["c@0", "a@1", "b@2"]);
}

#[tokio::test]
async fn a_save_on_an_older_version_is_refused_with_the_current_one() {
    let api = Api::new().await;
    let id = api.page("Home", None).await;
    let path = format!("/pages/{id}");
    api.edit(ALICE, id, json!({ "version": 1, "content": "alice's" }))
        .await;

    for body in [
        json!({ "version": 1, "content": "bob's" }),
        json!({ "version": 1, "title": "Bob's" }),
        json!({ "version": 1, "replacements": [{ "old_text": "alice", "new_text": "bob" }] }),
        // Not one it can be based on, either.
        json!({ "version": 9, "content": "bob's" }),
    ] {
        let (status, answer) = api.call(BOB, Method::PATCH, &path, body).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(answer["current"]["version"], 2);
        assert_eq!(answer["current"]["content"], "alice's");
        assert_eq!(answer["current"]["updated_by"], "alice");
    }
    // Over it, knowingly.
    let saved = api
        .edit(BOB, id, json!({ "version": 2, "content": "bob's" }))
        .await;
    assert_eq!(saved["version"], 3);
    // The same save again (its answer got lost): it's what's there.
    let again = api
        .edit(BOB, id, json!({ "version": 2, "content": "bob's" }))
        .await;
    assert_eq!(again, saved);
}

/// The same person's autosaves are one version, but a second tab still can't overwrite them.
#[tokio::test]
async fn two_tabs_of_one_person_conflict() {
    let api = Api::new().await;
    let id = api.page("Home", None).await;
    let first = api
        .edit(ALICE, id, json!({ "version": 1, "content": "one" }))
        .await;
    let other_tab = first["version"].clone();
    api.edit(
        ALICE,
        id,
        json!({ "version": other_tab, "content": "one two" }),
    )
    .await;
    assert_eq!(api.versions(id).await.len(), 2);

    let (status, answer) = api
        .call(
            ALICE,
            Method::PATCH,
            &format!("/pages/{id}"),
            json!({ "version": other_tab, "content": "one three" }),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(answer["current"]["content"], "one two");
}

#[tokio::test]
async fn parallel_saves_have_one_winner() {
    let api = Api::new().await;
    let id = api.page("Home", None).await;
    let path = format!("/pages/{id}");
    let saves = (0..12).map(|i| {
        let body = json!({ "version": 1, "content": format!("save {i}") });
        api.call(ALICE, Method::PATCH, &path, body)
    });
    let statuses: Vec<_> = futures_util::future::join_all(saves)
        .await
        .into_iter()
        .map(|(status, _)| status)
        .collect();
    let count = |wanted| statuses.iter().filter(|status| **status == wanted).count();
    assert_eq!(count(StatusCode::OK), 1, "{statuses:?}");
    assert_eq!(count(StatusCode::CONFLICT), 11, "{statuses:?}");
}

#[tokio::test]
async fn replacements_change_text_thats_there_once() {
    let api = Api::new().await;
    let id = api.page("Home", None).await;
    let content = "# Ports\n\n- web: 80\n- api: 80\n- ünï: aaa\n";
    api.edit(ALICE, id, json!({ "version": 1, "content": content }))
        .await;
    let path = format!("/pages/{id}");
    for (old, why) in [
        ("80", "more than once"),
        ("aa", "more than once"),
        ("- db: 1", "isn't in the page"),
        ("", "is empty"),
    ] {
        // The first one fits; none is made when another doesn't.
        let body = json!({ "version": 2, "replacements": [
            { "old_text": "web", "new_text": "www" },
            { "old_text": old, "new_text": "x" },
        ] });
        let (status, answer) = api.call(SESSION, Method::PATCH, &path, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let error = answer["error"].as_str().unwrap();
        assert!(
            error.contains(why) && error.contains("replacement 2"),
            "{error}"
        );
    }
    let body = json!({ "version": 2, "replacements": [
        { "old_text": "web: 80", "new_text": "web: 8080" },
        { "old_text": "8080\n", "new_text": "8081\n" },
        { "old_text": "ünï: aaa", "new_text": "ű" },
    ] });
    let nul = json!({ "version": 2, "replacements": [{ "old_text": "web", "new_text": "\0" }] });
    let (status, _) = api.call(SESSION, Method::PATCH, &path, nul).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let page = api.edit(SESSION, id, body).await;
    assert_eq!(page["content"], "# Ports\n\n- web: 8081\n- api: 80\n- ű\n");
    assert_eq!(page["version"], 3);
}

#[tokio::test]
async fn every_change_names_who_made_it() {
    let api = Api::new().await;
    let parent = api.page("Parent", None).await;
    let id = api.page("Home", None).await;
    let path = format!("/pages/{id}");
    api.edit(BOB, id, json!({ "version": 1, "title": "Start" }))
        .await;
    api.edit(SESSION, id, json!({ "version": 2, "content": "text" }))
        .await;
    let to = json!({ "parent_id": parent });
    api.ok(SESSION, Method::POST, &format!("{path}/move"), to)
        .await;
    api.ok(BOB, Method::DELETE, &path, Value::Null).await;
    api.ok(
        SESSION,
        Method::POST,
        &format!("{path}/restore"),
        Value::Null,
    )
    .await;

    // A session's change is the user's, and names the session.
    let versions = api.get(&format!("{path}/versions")).await;
    let who: Vec<_> = versions
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .map(|v| {
            (
                v["version"].as_i64().unwrap(),
                v["kind"].as_str().unwrap(),
                v["username"].as_str().unwrap(),
                v["package"].as_str(),
                v["session_id"].as_i64(),
            )
        })
        .collect();
    let agent = Some("agent");
    assert_eq!(
        who,
        [
            (1, "create", "alice", None, None),
            (2, "rename", "bob", None, None),
            (3, "edit", "alice", agent, Some(7)),
            (4, "move", "alice", agent, Some(7)),
            (5, "delete", "bob", None, None),
            (6, "restore", "alice", agent, Some(7)),
        ]
    );
    assert_eq!(versions[4]["summary"], "Renamed from “Home” to “Start”");

    // Each has the page as it was after it.
    let renamed = api.get(&format!("{path}/versions/2")).await;
    assert_eq!(renamed["title"], "Start");
    assert_eq!(renamed["content"], "");
    assert_eq!(renamed["parent_id"], Value::Null);
    let moved = api.get(&format!("{path}/versions/4")).await;
    assert_eq!(moved["content"], "text");
    assert_eq!(moved["parent_id"], parent);
    assert_eq!(moved["position"], 0);

    // In parts.
    let part = api.get(&format!("{path}/versions?limit=2&before=5")).await;
    let numbers: Vec<_> = part
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["version"].as_i64().unwrap())
        .collect();
    assert_eq!(numbers, [4, 3]);
    let (status, _) = api
        .call(ALICE, Method::GET, "/pages/99/versions", Value::Null)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn autosaves_in_one_sitting_are_one_version() {
    let api = Api::new().await;
    let id = api.page("Home", None).await;
    // The wiki's own page: the user, in this package.
    let own_page = [ALICE, &[("x-brxsys-source-pkg", "wiki")]].concat();
    let mut version = 1;
    let mut save = async |who: &[(&str, &str)], title: &str, content: &str| {
        let body = json!({ "version": version, "title": title, "content": content });
        version = api.edit(who, id, body).await["version"].as_i64().unwrap();
    };

    save(&own_page, "Home", "a").await;
    save(&own_page, "Home", "ab").await;
    api.pass("9 minutes").await;
    save(&own_page, "Hom", "ab").await;
    save(&own_page, "Homepage", "abc").await;
    let sitting = "edit: Renamed from “Home” to “Homepage”, and edited the text";
    assert_eq!(
        api.versions(id).await,
        [sitting, "create: Created the page"]
    );

    // After a break it's a new one.
    api.pass("11 minutes").await;
    save(&own_page, "Homepage", "abcd").await;
    // After someone else's change too.
    save(BOB, "Homepage", "bob").await;
    save(&own_page, "Homepage", "abcd").await;
    let versions = api.versions(id).await;
    assert_eq!(versions.len(), 5, "{versions:?}");

    // A session's changes never merge, with each other or with its user's.
    save(SESSION, "Homepage", "s1").await;
    save(SESSION, "Homepage", "s2").await;
    save(&own_page, "Homepage", "me").await;
    let versions = api.versions(id).await;
    assert_eq!(versions.len(), 8, "{versions:?}");

    // Nor do edits around a move.
    api.move_to(id, json!({ "parent_id": null })).await;
    let parent = api.page("Parent", None).await;
    let (_, moved) = api.move_to(id, json!({ "parent_id": parent })).await;
    let body = json!({ "version": moved["version"], "content": "after" });
    api.edit(&own_page, id, body).await;
    let versions = api.versions(id).await;
    assert_eq!(versions.len(), 10, "{versions:?}");

    // The latest version is the page's.
    let page = api.get(&format!("/pages/{id}")).await;
    let latest = api
        .get(&format!("/pages/{id}/versions/{}", page["version"]))
        .await;
    assert_eq!(latest["content"], "after");
}

#[tokio::test]
async fn deleting_hides_the_subpages_and_restoring_brings_them_back() {
    let api = Api::new().await;
    let a = api.page("a", None).await;
    let b = api.page("b", None).await;
    api.page("c", None).await;
    let b1 = api.page("b1", Some(b)).await;
    let b2 = api.page("b2", Some(b1)).await;
    let old = api.page("deleted before", Some(b)).await;
    let delete = async |id: i64| {
        api.ok(ALICE, Method::DELETE, &format!("/pages/{id}"), Value::Null)
            .await
    };
    let restore = async |id: i64| {
        let path = format!("/pages/{id}/restore");
        api.call(BOB, Method::POST, &path, Value::Null).await
    };
    delete(old).await;
    api.pass("1 second").await;
    delete(b).await;
    assert_eq!(api.tree().await, ["a@0", "c@0"]);
    assert_eq!(
        api.versions(b).await[0],
        "delete: Deleted the page with its 2 subpages"
    );

    // Neither it nor its subpages can be read or changed.
    for id in [b, b1, b2] {
        let path = format!("/pages/{id}");
        for (method, path, body) in [
            (Method::GET, path.clone(), Value::Null),
            (
                Method::PATCH,
                path.clone(),
                json!({ "version": 1, "title": "x" }),
            ),
            (Method::DELETE, path.clone(), Value::Null),
            (Method::POST, format!("{path}/move"), json!({ "index": 0 })),
        ] {
            let (status, answer) = api.call(ALICE, method, &path, body).await;
            assert_eq!(status, StatusCode::NOT_FOUND);
            let error = answer["error"].as_str().unwrap();
            assert!(error.contains("deleted"), "{error}");
        }
    }
    let deleted = api.get("/deleted").await;
    assert_eq!(deleted[0]["title"], "b");
    assert_eq!(deleted[0]["subpages"], 2);
    assert_eq!(deleted[0]["deleted_by"], "alice");
    assert_eq!(deleted[1]["title"], "deleted before");

    // A subpage comes back with the page it went with.
    let (status, answer) = restore(b2).await;
    assert_eq!(status, StatusCode::CONFLICT, "{answer}");
    let (status, page) = restore(b).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page["position"], 1);
    // In its old place, with what went with it, and not what was deleted before.
    assert_eq!(api.tree().await, ["a@0", "b@0", "b1@1", "b2@2", "c@0"]);
    assert_eq!(api.versions(b).await[0], "restore: Restored the page");
    let (status, _) = restore(b).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = restore(99).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // With its parent gone, a page comes back at the top.
    delete(b2).await;
    delete(b).await;
    delete(a).await;
    let (status, page) = restore(b2).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page["parent_id"], Value::Null);
    assert_eq!(api.tree().await, ["c@0", "b2@0"]);
    // Its old parent comes back without it.
    restore(b).await;
    assert_eq!(api.tree().await, ["c@0", "b@0", "b1@1", "b2@0"]);
}

#[tokio::test]
async fn changes_are_streamed() {
    let api = Api::new().await;
    let response = api
        .raw(ALICE, Method::GET, "/events/stream", &[], Body::empty())
        .await;
    let mut stream = response.into_body().into_data_stream();
    let mut next = async || String::from_utf8(stream.next().await.unwrap().unwrap().to_vec());
    assert!(next().await.unwrap().contains("ready"));
    let id = api.page("Home", None).await;
    let event = next().await.unwrap();
    assert!(event.starts_with("event: event"), "{event}");
    assert!(event.contains(&format!("\"page_id\":{id}")), "{event}");
    assert!(event.contains("\"kind\":\"create\""), "{event}");
}

#[tokio::test]
async fn files_are_stored_and_served() {
    let api = Api::new().await;
    let upload = async |name: &str, kind: &str, bytes: Vec<u8>| -> Value {
        let path = format!("/files?filename={name}");
        let headers = [("content-type", kind)];
        let response = api
            .raw(ALICE, Method::POST, &path, &headers, Body::from(bytes))
            .await;
        assert_eq!(response.status(), StatusCode::CREATED);
        serde_json::from_slice(&body_of(response).await).unwrap()
    };
    let image = upload("..%2Fshot.png", "image/png", vec![1, 2, 3]).await;
    assert_eq!(image["filename"], "shot.png");
    assert_eq!(image["uploaded_by"], "alice");
    let bytes: Vec<u8> = (0..100u8).collect();
    let page = upload("page.html", "text/html", bytes.clone()).await;

    let get = async |id: &Value, headers: &[(&str, &str)]| {
        let path = format!("/files/{id}");
        api.raw(PACKAGE, Method::GET, &path, headers, Body::empty())
            .await
    };
    let response = get(&image["id"], &[]).await;
    assert_eq!(response.headers()["content-type"], "image/png");
    let disposition = |response: &Response| {
        let value = &response.headers()["content-disposition"];
        value.to_str().unwrap().to_owned()
    };
    assert!(disposition(&response).starts_with("inline"));
    assert_eq!(body_of(response).await, [1, 2, 3]);
    // Not shown in the system's origin, where it could run scripts.
    assert!(disposition(&get(&page["id"], &[]).await).starts_with("attachment"));

    // In parts, so a video can be seeked in.
    let part = get(&page["id"], &[("range", "bytes=95-")]).await;
    assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(part.headers()["content-range"], "bytes 95-99/100");
    assert_eq!(body_of(part).await, bytes[95..]);
    let past = get(&page["id"], &[("range", "bytes=100-")]).await;
    assert_eq!(past.status(), StatusCode::RANGE_NOT_SATISFIABLE);

    assert_eq!(get(&json!(99), &[]).await.status(), StatusCode::NOT_FOUND);
    for path in ["/files", "/files?filename=empty.txt"] {
        let response = api.raw(ALICE, Method::POST, path, &[], Body::empty()).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{path}");
    }
    let too_long = [("content-length", "209715201")];
    let response = api
        .raw(
            ALICE,
            Method::POST,
            "/files?filename=big.bin",
            &too_long,
            Body::from("x"),
        )
        .await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    // Nothing left behind by the refused ones.
    assert_eq!(api.stored(), ["1", "2"]);
}

impl Api {
    /// Goes back to before a version, from the page's latest.
    async fn go_back(&self, id: i64, before: i64) -> (StatusCode, Value) {
        let version = self.get(&format!("/pages/{id}")).await["version"].clone();
        let body = json!({ "before": before, "version": version });
        self.call(BOB, Method::POST, &format!("/pages/{id}/revert"), body)
            .await
    }

    async fn delete(&self, id: i64) {
        self.ok(ALICE, Method::DELETE, &format!("/pages/{id}"), Value::Null)
            .await;
    }
}

#[tokio::test]
async fn going_back_undoes_the_later_changes_and_can_be_undone() {
    let api = Api::new().await;
    api.page("first", None).await;
    let parent = api.page("Parent", None).await;
    let id = api.page("Home", None).await;
    api.edit(ALICE, id, json!({ "version": 1, "content": "one" }))
        .await;
    api.edit(SESSION, id, json!({ "version": 2, "title": "Start" }))
        .await;
    api.move_to(id, json!({ "parent_id": parent })).await;
    api.edit(BOB, id, json!({ "version": 4, "content": "two" }))
        .await;

    // What the page asks about first.
    let renamed = api.get(&format!("/pages/{id}/versions/3")).await;
    assert_eq!(
        (&renamed["previous"], &renamed["later"], &renamed["latest"]),
        (&json!(2), &json!(2), &json!(5))
    );

    let (status, page) = api.go_back(id, 3).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(page["title"], "Home");
    assert_eq!(page["content"], "one");
    assert_eq!(page["parent_id"], Value::Null);
    assert_eq!(page["position"], 2);
    assert_eq!(page["version"], 6);
    assert_eq!(page["stays"], Value::Null);
    assert_eq!(page["updated_by"], "bob");
    let versions = api.versions(id).await;
    assert_eq!(versions.len(), 6);
    assert_eq!(
        versions[0],
        "revert: Went back to before the last 3 changes, renamed from “Start” to “Home”, \
         moved from “Parent” to the top"
    );

    // Going back to before that brings all of it back.
    let (_, page) = api.go_back(id, 6).await;
    assert_eq!(page["title"], "Start");
    assert_eq!(page["content"], "two");
    assert_eq!(page["parent_id"], parent);
    assert_eq!(api.tree().await, ["first@0", "Parent@0", "Start@1"]);
    assert_eq!(api.versions(id).await.len(), 7);
}

#[tokio::test]
async fn going_back_keeps_a_place_that_wasnt_changed() {
    let api = Api::new().await;
    let a = api.page("a", None).await;
    let b = api.page("b", None).await;
    api.page("c", None).await;
    api.edit(ALICE, b, json!({ "version": 1, "content": "text" }))
        .await;
    // Its siblings shift it, which is no change of its own.
    let first = json!({ "title": "first", "index": 0 });
    api.ok(ALICE, Method::POST, "/pages", first).await;
    api.go_back(b, 2).await;
    assert_eq!(api.tree().await, ["first@0", "a@0", "b@0", "c@0"]);
    assert_eq!(
        api.versions(b).await[0],
        "revert: Went back to before the last change"
    );

    // A move is undone to where the page was right before it, shifted or not.
    let (_, moved) = api.move_to(b, json!({ "parent_id": a })).await;
    api.go_back(b, moved["version"].as_i64().unwrap()).await;
    assert_eq!(api.tree().await, ["first@0", "a@0", "b@0", "c@0"]);
    let (_, moved) = api.move_to(b, json!({ "index": 0 })).await;
    assert_eq!(
        api.versions(b).await[0],
        "move: Moved from place 3 to 1 among its siblings"
    );
    api.go_back(b, moved["version"].as_i64().unwrap()).await;
    assert_eq!(api.tree().await, ["first@0", "a@0", "b@0", "c@0"]);
}

#[tokio::test]
async fn going_back_to_a_parent_thats_gone_keeps_the_place() {
    let api = Api::new().await;
    let old = api.page("Old", None).await;
    let new = api.page("New", None).await;
    let id = api.page("Home", Some(old)).await;
    api.edit(ALICE, id, json!({ "version": 1, "content": "text" }))
        .await;
    api.move_to(id, json!({ "parent_id": new })).await;
    api.delete(old).await;

    let (status, page) = api.go_back(id, 2).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(page["content"], "");
    assert_eq!(page["parent_id"], new);
    assert_eq!(page["stays"], "the page it was under is deleted");
    assert_eq!(
        api.versions(id).await[0],
        "revert: Went back to before the last 2 changes. It stays where it is, as the page it \
         was under is deleted"
    );
    // Only the move is left to undo, which can't be: nothing changes, and it says why.
    let (_, page) = api.go_back(id, 3).await;
    assert_eq!(page["content"], "text");
    let (_, page) = api.go_back(id, 5).await;
    assert_eq!(page["content"], "");
    let count = api.versions(id).await.len();
    let (_, moved) = api.move_to(id, json!({ "parent_id": null })).await;
    api.delete(new).await;
    let (status, page) = api.go_back(id, moved["version"].as_i64().unwrap()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page["version"], moved["version"]);
    assert_eq!(page["stays"], "the page it was under is deleted");
    assert_eq!(api.versions(id).await.len(), count + 1);
}

#[tokio::test]
async fn going_back_never_puts_a_page_into_its_own_subpages() {
    let api = Api::new().await;
    let a = api.page("a", None).await;
    let b = api.page("b", Some(a)).await;
    let c = api.page("c", Some(b)).await;
    api.move_to(b, json!({ "parent_id": null })).await;
    api.move_to(a, json!({ "parent_id": c })).await;
    let (status, page) = api.go_back(b, 2).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        page["stays"],
        "the page it was under is one of its subpages now"
    );
    assert_eq!(api.tree().await, ["b@0", "c@1", "a@2"]);
}

#[tokio::test]
async fn going_back_is_refused_when_it_isnt_what_was_seen() {
    let api = Api::new().await;
    let id = api.page("Home", None).await;
    api.edit(ALICE, id, json!({ "version": 1, "content": "one" }))
        .await;
    api.edit(BOB, id, json!({ "version": 2, "content": "two" }))
        .await;
    let path = format!("/pages/{id}/revert");
    let body = json!({ "before": 2, "version": 2 });
    let (status, answer) = api.call(ALICE, Method::POST, &path, body).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(answer["current"]["content"], "two");
    for before in [0, 1, 9] {
        let (status, answer) = api.go_back(id, before).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{before}: {answer}");
    }
    let body = json!({ "before": 2, "version": 3 });
    let (status, _) = api.call(PACKAGE, Method::POST, &path, body.clone()).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(api.versions(id).await.len(), 3);
    api.delete(id).await;
    let (status, _) = api.call(ALICE, Method::POST, &path, body).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// A restored page can go back to before it was deleted, and to the parent it lost then.
#[tokio::test]
async fn going_back_crosses_a_restore() {
    let api = Api::new().await;
    let parent = api.page("Parent", None).await;
    let id = api.page("Home", Some(parent)).await;
    api.edit(ALICE, id, json!({ "version": 1, "content": "text" }))
        .await;
    api.delete(id).await;
    api.delete(parent).await;
    let restore = async |id: i64| {
        api.ok(
            ALICE,
            Method::POST,
            &format!("/pages/{id}/restore"),
            Value::Null,
        )
        .await
    };
    restore(id).await;
    restore(parent).await;
    let (_, page) = api.go_back(id, 2).await;
    assert_eq!(page["content"], "");
    assert_eq!(page["parent_id"], parent);
}

#[tokio::test]
async fn deleted_pages_name_the_session_that_deleted_them() {
    let api = Api::new().await;
    let id = api.page("Home", None).await;
    api.ok(
        SESSION,
        Method::DELETE,
        &format!("/pages/{id}"),
        Value::Null,
    )
    .await;
    let deleted = api.get("/deleted").await;
    assert_eq!(deleted[0]["deleted_by"], "alice");
    assert_eq!(deleted[0]["package"], "agent");
    assert_eq!(deleted[0]["session_id"], 7);
}

/// The versions made before going back was there.
#[tokio::test]
async fn older_versions_are_kept_with_where_their_moves_came_from() {
    let dir = tempfile::tempdir().unwrap();
    let db = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new()
            .filename(dir.path().join("wiki.db"))
            .create_if_missing(true),
    )
    .await
    .unwrap();
    for sql in [
        include_str!("../../migrations/20261225000000_pages.sql"),
        "INSERT INTO pages (id, position, title, created_by, updated_by)
         VALUES (1, 0, 'a', 'x', 'x'), (2, 1, 'b', 'x', 'x');
         INSERT INTO versions (id, page_id, number, kind, summary, title, content, parent_id,
                               position, user_id, username, package, session_id)
         VALUES (1, 2, 1, 'create', '', 'b', '', NULL, 4, 1, 'x', NULL, NULL),
                (2, 2, 3, 'move', '', 'b', '', 1, 0, 1, 'x', 'agent', 7),
                (3, 2, 4, 'delete', '', 'b', '', 1, 0, 1, 'x', NULL, NULL),
                (4, 2, 5, 'restore', '', 'b', '', 1, 0, 1, 'x', NULL, NULL),
                (9, 1, 1, 'create', '', 'a', 'text', NULL, 0, 1, 'x', NULL, NULL);",
        include_str!("../../migrations/20261226000000_revert.sql"),
        "INSERT INTO versions (page_id, number, kind, summary, title, content, position, user_id,
                               username)
         VALUES (1, 2, 'revert', '', 'a', '', 0, 1, 'x');",
    ] {
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
            .execute(&db)
            .await
            .unwrap();
    }
    let rows: Vec<(i64, i64, Option<i64>, Option<i64>)> =
        sqlx::query_as("SELECT id, number, old_position, session_id FROM versions ORDER BY id")
            .fetch_all(&db)
            .await
            .unwrap();
    assert_eq!(
        rows,
        [
            (1, 1, None, None),
            (2, 3, Some(4), Some(7)),
            (3, 4, None, None),
            (4, 5, None, None),
            (9, 1, None, None),
            (10, 2, None, None),
        ]
    );
}

#[tokio::test]
async fn a_change_says_what_it_did_in_the_history() {
    let api = Api::new().await;
    let new = json!({ "title": "Backups", "content": "a", "summary": " How they're made " });
    let id = api.ok(SESSION, Method::POST, "/pages", new).await["id"]
        .as_i64()
        .unwrap();
    let edit = json!({ "version": 1, "content": "b", "summary": "Corrected the time" });
    api.edit(SESSION, id, edit).await;
    // A new name is told whatever the summary says.
    let edit = json!({ "version": 2, "title": "Copies", "summary": "A clearer name" });
    api.edit(SESSION, id, edit).await;
    let edit = json!({ "version": 3, "content": "c", "summary": "  " });
    api.edit(SESSION, id, edit).await;
    assert_eq!(
        api.versions(id).await,
        [
            "edit: Edited the text",
            "rename: Renamed from “Backups” to “Copies”: A clearer name",
            "edit: Corrected the time",
            "create: Created the page: How they're made",
        ]
    );

    let page = format!("/pages/{id}");
    for summary in ["x".repeat(301), "two\nlines".into()] {
        let edit = json!({ "version": 4, "content": "d", "summary": summary });
        let (status, answer) = api.call(SESSION, Method::PATCH, &page, edit).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
        let new = json!({ "title": "x", "summary": summary });
        let (status, _) = api.call(SESSION, Method::POST, "/pages", new).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    assert_eq!(api.get(&page).await["version"], 4);
}

/// A person's own saves are merged, but not one with a summary into those before it.
#[tokio::test]
async fn a_summary_doesnt_describe_the_saves_before_it() {
    let api = Api::new().await;
    let id = api.page("Home", None).await;
    api.edit(ALICE, id, json!({ "version": 1, "content": "a" })).await;
    let edit = json!({ "version": 2, "content": "b", "summary": "Only b" });
    api.edit(ALICE, id, edit).await;
    assert_eq!(
        api.versions(id).await,
        ["edit: Only b", "edit: Edited the text", "create: Created the page"]
    );
}

/// Alice's thread on a page's text: its id.
async fn thread(api: &Api, page: i64, quote: &str, body: &str) -> i64 {
    let new = json!({ "quote": quote, "prefix": "The ", "suffix": " end", "position": 4, "body": body });
    api.ok(ALICE, Method::POST, &format!("/pages/{page}/threads"), new)
        .await["id"]
        .as_i64()
        .unwrap()
}

fn bodies(thread: &Value) -> Vec<&str> {
    let comments = thread["comments"].as_array().unwrap();
    comments.iter().map(|c| c["body"].as_str().unwrap()).collect()
}

#[tokio::test]
async fn threads_are_started_answered_resolved_and_reopened() {
    let api = Api::new().await;
    let page = api.page("Home", None).await;
    let first = thread(&api, page, "one", " Why?\n").await;
    let second = thread(&api, page, "two", "Really?").await;
    let threads = format!("/pages/{page}/threads");

    let reply = json!({ "body": "Fixed" });
    let path = format!("/threads/{first}/comments");
    let answered = api.ok(SESSION, Method::POST, &path, reply.clone()).await;
    assert_eq!(bodies(&answered), ["Why?", "Fixed"]);
    let by_session = &answered["comments"][1];
    assert_eq!(by_session["username"], "alice");
    assert_eq!(by_session["package"], "agent");
    assert_eq!(by_session["session_id"], 7);
    assert_eq!(answered["comments"][0]["package"], Value::Null);

    let resolve = format!("/threads/{first}/resolve");
    let resolved = api.ok(SESSION, Method::POST, &resolve, Value::Null).await;
    assert_eq!(resolved["resolved_by"], "alice");
    assert_eq!(resolved["resolved_session"], 7);
    // Who did it first stays.
    let again = api.ok(BOB, Method::POST, &resolve, Value::Null).await;
    assert_eq!(again["resolved_at"], resolved["resolved_at"]);
    assert_eq!(again["resolved_by"], "alice");
    let (status, _) = api.call(BOB, Method::POST, &path, reply).await;
    assert_eq!(status, StatusCode::CONFLICT);

    let ids = async |query: &str| -> Vec<i64> {
        let list = api.get(&format!("{threads}{query}")).await;
        let list = list.as_array().unwrap();
        list.iter().map(|t| t["id"].as_i64().unwrap()).collect()
    };
    assert_eq!(ids("").await, [first, second]);
    assert_eq!(ids("?resolved=true").await, [first]);
    assert_eq!(ids("?resolved=false").await, [second]);

    let path = format!("/threads/{first}/reopen");
    let open = api.ok(BOB, Method::POST, &path, Value::Null).await;
    assert_eq!(open["resolved_at"], Value::Null);
    assert_eq!(open["resolved_by"], Value::Null);
    assert_eq!(bodies(&open), ["Why?", "Fixed"]);
    assert_eq!(ids("?resolved=false").await, [first, second]);
}

#[tokio::test]
async fn only_who_wrote_a_comment_changes_it() {
    let api = Api::new().await;
    let page = api.page("Home", None).await;
    let id = thread(&api, page, "one", "mine").await;
    let path = format!("/threads/{id}/comments");
    let answered = api
        .ok(SESSION, Method::POST, &path, json!({ "body": "the agent's" }))
        .await;
    let of = |index: usize| format!("/comments/{}", answered["comments"][index]["id"]);
    let (mine, agents) = (of(0), of(1));
    let new = json!({ "body": "changed" });
    for (who, path) in [(BOB, &mine), (SESSION, &mine), (BOB, &agents), (ALICE, &agents)] {
        let (status, _) = api.call(who, Method::PATCH, path, new.clone()).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
    for (who, path) in [(BOB, &mine), (SESSION, &mine), (BOB, &agents)] {
        let (status, _) = api.call(who, Method::DELETE, path, Value::Null).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    let same = api.ok(ALICE, Method::PATCH, &mine, json!({ "body": "mine" })).await;
    assert_eq!(same["comments"][0]["edited_at"], Value::Null);
    let edited = api.ok(ALICE, Method::PATCH, &mine, new.clone()).await;
    assert_eq!(bodies(&edited), ["changed", "the agent's"]);
    assert!(edited["comments"][0]["edited_at"].is_string());
    api.ok(SESSION, Method::PATCH, &agents, new).await;

    // What the agent wrote for alice is hers to delete, and the thread goes with its last comment.
    api.ok(ALICE, Method::DELETE, &mine, Value::Null).await;
    let threads = api.get(&format!("/pages/{page}/threads")).await;
    assert_eq!(bodies(&threads[0]), ["changed"]);
    api.ok(ALICE, Method::DELETE, &agents, Value::Null).await;
    assert_eq!(api.get(&format!("/pages/{page}/threads")).await, json!([]));
    let (status, _) = api.call(ALICE, Method::DELETE, &agents, Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_thread_follows_its_text_and_remembers_the_first() {
    let api = Api::new().await;
    let page = api.page("Home", None).await;
    let id = thread(&api, page, "one", "a").await;
    let other = api.page("Other", None).await;
    let elsewhere = thread(&api, other, "one", "b").await;
    let anchor = |thread: i64, quote: &str| {
        json!({ "thread_id": thread, "quote": quote, "prefix": "", "suffix": ".", "position": 9 })
    };
    let anchors = format!("/pages/{page}/anchors");

    // One that's gone and one of another page change nothing.
    let all = [anchor(id, "one and a half"), anchor(999, "x"), anchor(elsewhere, "x")];
    let body = json!({ "version": 1, "anchors": all });
    api.ok(BOB, Method::PUT, &anchors, body).await;
    let threads = api.get(&format!("/pages/{page}/threads")).await;
    assert_eq!(threads[0]["quote"], "one and a half");
    assert_eq!(threads[0]["position"], 9);
    assert_eq!(threads[0]["original_quote"], "one");
    assert_eq!(threads[0]["original_prefix"], "The ");
    let threads = api.get(&format!("/pages/{other}/threads")).await;
    assert_eq!(threads[0]["quote"], "one");

    // Found in a text that isn't the page's any more.
    api.edit(ALICE, page, json!({ "version": 1, "content": "x" })).await;
    let stale = json!({ "version": 1, "anchors": [anchor(id, "y")] });
    let (status, _) = api.call(ALICE, Method::PUT, &anchors, stale).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let empty = json!({ "version": 2, "anchors": [anchor(id, " ")] });
    let (status, _) = api.call(ALICE, Method::PUT, &anchors, empty).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn comments_leave_the_page_alone() {
    let api = Api::new().await;
    let page = api.page("Home", None).await;
    let path = format!("/pages/{page}");
    let before = api.get(&path).await;
    let mut changes = api.state.events.subscribe();
    let id = thread(&api, page, "one", "zebra").await;
    let event = changes.try_recv().unwrap();
    assert_eq!((event.page_id, event.kind, event.version), (page, "comment", 1));
    let resolve = format!("/threads/{id}/resolve");
    api.ok(ALICE, Method::POST, &resolve, Value::Null).await;
    assert_eq!(api.get(&path).await, before);
    assert_eq!(api.versions(page).await, ["create: Created the page"]);

    // They're hidden with a deleted page, and come back with it.
    api.ok(ALICE, Method::DELETE, &path, Value::Null).await;
    let threads = format!("{path}/threads");
    for (method, path) in [(Method::GET, &threads), (Method::POST, &resolve)] {
        let (status, _) = api.call(ALICE, method, path, Value::Null).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    api.ok(ALICE, Method::POST, &format!("{path}/restore"), Value::Null).await;
    assert_eq!(bodies(&api.get(&threads).await[0]), ["zebra"]);
}

#[tokio::test]
async fn refuses_comments_that_cant_be() {
    let api = Api::new().await;
    let page = api.page("Home", None).await;
    let id = thread(&api, page, "one", "a").await;
    let threads = format!("/pages/{page}/threads");
    let long = |max: usize| "é".repeat(max + 1);
    for body in [
        json!({ "quote": "one", "body": " \n" }),
        json!({ "quote": " ", "body": "a" }),
        json!({ "quote": "one" }),
        json!({ "quote": "one", "body": "a\u{0}b" }),
        json!({ "quote": "one", "body": long(10_000) }),
        json!({ "quote": long(20_000), "body": "a" }),
        json!({ "quote": "one", "body": "a", "prefix": long(200) }),
        json!({ "quote": "one", "body": "a", "position": -1 }),
    ] {
        let (status, _) = api.call(ALICE, Method::POST, &threads, body).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    let reply = format!("/threads/{id}/comments");
    let (status, _) = api.call(ALICE, Method::POST, &reply, json!({ "body": "" })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    for (method, path) in [
        (Method::GET, "/pages/99/threads"),
        (Method::POST, "/threads/99/resolve"),
        (Method::DELETE, "/comments/99"),
    ] {
        let (status, _) = api.call(ALICE, method, path, Value::Null).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
}
