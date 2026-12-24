//! The sounds a user's chat pages play when a run finishes or waits for an approval: one of the
//! sound sets the frontend has (see its `soundSets.ts`), or the user's own files. Each user has
//! their own choice, the same on all their devices; whether a browser plays them at all is that
//! browser's setting and isn't kept here.

use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, Query, State, rejection::BytesRejection},
    http::{
        StatusCode,
        header::{CACHE_CONTROL, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS},
    },
    response::IntoResponse,
    routing::{get, put},
};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::{AppState, error::ApiError, user::User};

/// The set a user who chose none has.
const DEFAULT_SET: &str = "steps";
/// The sets there are, as in the frontend's `soundSets.ts`; `custom` is the user's own files.
const SETS: [&str; 11] = [
    DEFAULT_SET,
    "shift",
    "pulse",
    "compute",
    "glide",
    "signal",
    "focus",
    "resolve",
    "servo",
    "hum",
    "custom",
];
/// The events with a sound.
const KINDS: [&str; 2] = ["done", "approval"];
/// The largest custom sound.
const MAX_BYTES: usize = 2 * 1024 * 1024;
/// The longest name kept of a custom sound's file, in characters.
const MAX_NAME: usize = 200;

/// A user's choice.
#[derive(Serialize)]
struct Sounds {
    set: String,
    custom: Custom,
}

/// The user's own sounds; the default set's plays for an event without one.
#[derive(Serialize, Default)]
struct Custom {
    done: Option<CustomSound>,
    approval: Option<CustomSound>,
}

#[derive(Serialize)]
struct CustomSound {
    /// Another one once the file is replaced.
    id: i64,
    /// Its file's name.
    name: String,
}

pub fn router() -> Router<AppState> {
    Router::new().route("/sounds", get(show).put(choose)).route(
        "/sounds/custom/{kind}",
        put(upload)
            .get(download)
            .delete(remove)
            .layer(DefaultBodyLimit::max(MAX_BYTES)),
    )
}

async fn load(db: &SqlitePool, user: i64) -> Result<Sounds, ApiError> {
    let set: Option<String> =
        sqlx::query_scalar("SELECT sound_set FROM sound_choices WHERE user_id = ?")
            .bind(user)
            .fetch_optional(db)
            .await?;
    let files: Vec<(i64, String, String)> =
        sqlx::query_as("SELECT id, kind, name FROM custom_sounds WHERE user_id = ?")
            .bind(user)
            .fetch_all(db)
            .await?;
    let mut custom = Custom::default();
    for (id, kind, name) in files {
        let sound = Some(CustomSound { id, name });
        match kind.as_str() {
            "done" => custom.done = sound,
            _ => custom.approval = sound,
        }
    }
    Ok(Sounds {
        set: set.unwrap_or_else(|| DEFAULT_SET.into()),
        custom,
    })
}

async fn show(user: User, State(state): State<AppState>) -> Result<Json<Sounds>, ApiError> {
    Ok(Json(load(&state.db, user.0).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    set: String,
}

/// Chooses a set. The custom sounds stay when another set is chosen.
async fn choose(
    user: User,
    State(state): State<AppState>,
    Json(Choice { set }): Json<Choice>,
) -> Result<Json<Sounds>, ApiError> {
    if !SETS.contains(&set.as_str()) {
        return Err(ApiError::BadRequest(format!(
            "there's no such sound set; the sets are: {}",
            SETS.join(", ")
        )));
    }
    sqlx::query(
        "INSERT INTO sound_choices (user_id, sound_set) VALUES (?, ?)
         ON CONFLICT (user_id) DO UPDATE SET sound_set = excluded.sound_set",
    )
    .bind(user.0)
    .bind(set)
    .execute(&state.db)
    .await?;
    Ok(Json(load(&state.db, user.0).await?))
}

/// The event a path names; a 404 for any other.
fn known(kind: String) -> Result<String, ApiError> {
    match KINDS.contains(&kind.as_str()) {
        true => Ok(kind),
        false => Err(ApiError::NotFound),
    }
}

#[derive(Deserialize)]
struct UploadQuery {
    #[serde(default)]
    name: String,
}

/// Keeps the body as the user's sound for an event, instead of the one before. It's the page that
/// checks that a browser can play it: a file it can't play sounds like the default set.
async fn upload(
    user: User,
    State(state): State<AppState>,
    Path(kind): Path<String>,
    Query(query): Query<UploadQuery>,
    body: Result<Bytes, BytesRejection>,
) -> Result<Json<Sounds>, ApiError> {
    let kind = known(kind)?;
    let data = body.map_err(|err| match err.status() {
        StatusCode::PAYLOAD_TOO_LARGE => ApiError::BadRequest(format!(
            "a sound can be at most {} MB",
            MAX_BYTES / 1024 / 1024
        )),
        _ => ApiError::BadRequest(err.body_text()),
    })?;
    if data.is_empty() {
        return Err(ApiError::BadRequest("the file is empty".into()));
    }
    let name: String = query.name.trim().chars().take(MAX_NAME).collect();
    let name = if name.is_empty() {
        "sound".into()
    } else {
        name
    };
    // Replaces the row rather than updating it, for a new id.
    sqlx::query(
        "INSERT OR REPLACE INTO custom_sounds (user_id, kind, name, data) VALUES (?, ?, ?, ?)",
    )
    .bind(user.0)
    .bind(kind)
    .bind(name)
    .bind(data.to_vec())
    .execute(&state.db)
    .await?;
    Ok(Json(load(&state.db, user.0).await?))
}

/// The bytes of the user's own sound. Never as a type a browser would show: it's whatever they
/// uploaded, and the page decodes it itself.
async fn download(
    user: User,
    State(state): State<AppState>,
    Path(kind): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let data: Vec<u8> =
        sqlx::query_scalar("SELECT data FROM custom_sounds WHERE user_id = ? AND kind = ?")
            .bind(user.0)
            .bind(known(kind)?)
            .fetch_optional(&state.db)
            .await?
            .ok_or(ApiError::NotFound)?;
    Ok((
        [
            (CONTENT_TYPE, "application/octet-stream"),
            (X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (CACHE_CONTROL, "no-store"),
        ],
        data,
    ))
}

/// Deletes the user's own sound for an event, if there is one.
async fn remove(
    user: User,
    State(state): State<AppState>,
    Path(kind): Path<String>,
) -> Result<Json<Sounds>, ApiError> {
    sqlx::query("DELETE FROM custom_sounds WHERE user_id = ? AND kind = ?")
        .bind(user.0)
        .bind(known(kind)?)
        .execute(&state.db)
        .await?;
    Ok(Json(load(&state.db, user.0).await?))
}

#[cfg(test)]
mod tests {
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use serde_json::{Value, json};
    use tower::ServiceExt;

    use super::*;
    use crate::automations::tests::Agent;

    /// Calls the API with raw bytes, and gives the raw answer.
    async fn raw(
        agent: &Agent,
        method: &str,
        path: &str,
        user: i64,
        body: Vec<u8>,
    ) -> (StatusCode, Vec<u8>) {
        let request = Request::builder()
            .method(method)
            .uri(format!("/api{path}"))
            .header("x-brxsys-user", user.to_string())
            .body(Body::from(body))
            .unwrap();
        let response = agent.router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, body.to_vec())
    }

    #[tokio::test]
    async fn each_user_chooses_a_set() {
        let agent = Agent::new().await;
        let (code, sounds) = agent.call("GET", "/sounds", Some(1), None).await;
        assert_eq!(code, StatusCode::OK);
        let none = json!({ "done": null, "approval": null });
        assert_eq!(sounds, json!({ "set": "steps", "custom": none }));

        for set in ["pulse", "custom", "glide"] {
            let body = json!({ "set": set });
            let (code, sounds) = agent.call("PUT", "/sounds", Some(1), Some(body)).await;
            assert_eq!(code, StatusCode::OK);
            assert_eq!(sounds["set"], set);
        }
        let (code, _) = agent
            .call("PUT", "/sounds", Some(1), Some(json!({ "set": "nope" })))
            .await;
        assert_eq!(code, StatusCode::BAD_REQUEST);

        let (_, sounds) = agent.call("GET", "/sounds", Some(1), None).await;
        assert_eq!(sounds["set"], "glide");
        let (_, sounds) = agent.call("GET", "/sounds", Some(2), None).await;
        assert_eq!(sounds["set"], "steps", "another user's stays");
        let (code, _) = agent.call("GET", "/sounds", None, None).await;
        assert_eq!(code, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn custom_sounds_are_their_users() {
        let agent = Agent::new().await;
        let path = "/sounds/custom/done";
        let (code, _) = raw(&agent, "GET", path, 1, vec![]).await;
        assert_eq!(code, StatusCode::NOT_FOUND);

        let (code, body) = raw(
            &agent,
            "PUT",
            &format!("{path}?name=a%20b.wav"),
            1,
            vec![1, 2],
        )
        .await;
        assert_eq!(code, StatusCode::OK);
        let first: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(first["custom"]["done"]["name"], "a b.wav");
        assert_eq!(first["custom"]["approval"], Value::Null);
        assert_eq!(raw(&agent, "GET", path, 1, vec![]).await.1, [1, 2]);
        assert_eq!(
            raw(&agent, "GET", path, 2, vec![]).await.0,
            StatusCode::NOT_FOUND,
            "another user doesn't get it"
        );

        // A new file has a new id, so that no page plays the old one.
        let (_, body) = raw(&agent, "PUT", path, 1, vec![3]).await;
        let second: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(second["custom"]["done"]["name"], "sound");
        assert_ne!(
            second["custom"]["done"]["id"],
            first["custom"]["done"]["id"]
        );
        assert_eq!(raw(&agent, "GET", path, 1, vec![]).await.1, [3]);

        // Another user's delete leaves it.
        raw(&agent, "DELETE", path, 2, vec![]).await;
        assert_eq!(raw(&agent, "GET", path, 1, vec![]).await.0, StatusCode::OK);
        let (code, sounds) = agent.call("DELETE", path, Some(1), None).await;
        assert_eq!(code, StatusCode::OK);
        assert_eq!(sounds["custom"]["done"], Value::Null);
    }

    #[tokio::test]
    async fn refuses_bad_custom_sounds() {
        let agent = Agent::new().await;
        let put = |path: &'static str, body: Vec<u8>| raw(&agent, "PUT", path, 1, body);
        let path = "/sounds/custom/approval";
        assert_eq!(put(path, vec![]).await.0, StatusCode::BAD_REQUEST);
        assert_eq!(put(path, vec![0; MAX_BYTES]).await.0, StatusCode::OK);
        let (code, body) = put(path, vec![0; MAX_BYTES + 1]).await;
        assert_eq!(code, StatusCode::BAD_REQUEST);
        assert!(String::from_utf8_lossy(&body).contains("at most 2 MB"));
        let other = put("/sounds/custom/other", vec![1]).await;
        assert_eq!(other.0, StatusCode::NOT_FOUND);
    }
}
