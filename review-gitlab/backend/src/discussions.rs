//! The discussions of the provider API: what was said about a merge request, and what the user may
//! do. Everything is asked for and written with the user's own token.

use axum::{
    Json, Router,
    extract::State,
    http::{Method, StatusCode},
    routing::{get, post, put},
};
use brxsys_review_provider_api::{
    COMMENT_PATH, COMMENTS_PATH, Comment, DISCUSSION_PATH, DISCUSSIONS_PATH, Discussion,
    Discussions, May, NewDiscussion, Resolve, Text,
};
use reqwest::Url;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    AppState, address,
    error::{Body, Path, Query, Refusal},
    gitlab::Failure,
    positions::{Position, position},
    reviews::{Asked, Commits, Opened, open},
    user::User,
};

/// The access level from which users resolve everyone's discussions.
const DEVELOPER: u32 = 30;
/// The most characters that GitLab takes in a comment.
const MAX_TEXT: usize = 1_000_000;

pub fn router() -> Router<AppState> {
    Router::new()
        .route(DISCUSSIONS_PATH, get(list).post(start))
        .route(DISCUSSION_PATH, put(resolve))
        .route(COMMENTS_PATH, post(reply))
        .route(COMMENT_PATH, put(edit).delete(delete))
}

async fn list(
    user: User,
    State(state): State<AppState>,
    Query(asked): Query<Asked>,
) -> Result<Json<Discussions>, Refusal> {
    let opened = open(user, &state, &asked.url).await?;
    let found = opened.discussions().await;
    found.map(Json).map_err(|failure| opened.refusal(failure))
}

async fn start(
    user: User,
    State(state): State<AppState>,
    Query(asked): Query<Asked>,
    Body(new): Body<NewDiscussion>,
) -> Result<(StatusCode, Json<Discussion>), Refusal> {
    let key = key(asked.key)?;
    let mut body = json!({ "body": text(new.body)? });
    let opened = open(user, &state, &asked.url).await?;
    let writing = Writing::new(&opened).await?;
    let gone = |error: &str| Refusal::new(StatusCode::CONFLICT, error);
    let mut refused = "GitLab doesn’t take this comment.";
    if let Some(place) = new.place {
        refused = match place.lines {
            Some(_) => "GitLab doesn’t take a comment on these lines.",
            None => "GitLab doesn’t take a comment on this file.",
        };
        let read = |failure| opened.refusal(failure);
        let versions = opened.versions().await.map_err(read)?;
        let version = versions
            .iter()
            .find(|version| version.commits.name() == place.version)
            .ok_or_else(|| gone("GitLab doesn’t have these changes any more."))?;
        let files = opened.diffs(version).await.map_err(read)?;
        let position = files
            .into_iter()
            .map(|diff| diff.file())
            .find(|file| file.old_path == place.old_path && file.new_path == place.new_path)
            .and_then(|file| position(&place, &version.commits, file.diff.as_deref()));
        body["position"] = position.ok_or_else(|| gone("These lines aren’t in the changes."))?;
    }
    let url = writing.url(&["discussions"]);
    writing.once(&state, &key)?;
    let started = writing.post(&state, &key, url, body).await;
    let started: Thread = started.map_err(|failure| match failure {
        Failure::Other(400) => gone(refused),
        failure => writing.refusal(failure),
    })?;
    Ok((StatusCode::CREATED, Json(writing.read(started)?)))
}

async fn resolve(
    user: User,
    State(state): State<AppState>,
    Path(discussion): Path<String>,
    Query(asked): Query<Asked>,
    Body(Resolve { resolved }): Body<Resolve>,
) -> Result<Json<Discussion>, Refusal> {
    let opened = open(user, &state, &asked.url).await?;
    let writing = Writing::new(&opened).await?;
    let url = writing.url(&["discussions", id(&discussion)?]);
    let body = json!({ "resolved": resolved });
    let changed: Thread = writing.write(Method::PUT, url, body).await?;
    Ok(Json(writing.read(changed)?))
}

async fn reply(
    user: User,
    State(state): State<AppState>,
    Path(discussion): Path<String>,
    Query(asked): Query<Asked>,
    Body(new): Body<Text>,
) -> Result<(StatusCode, Json<Comment>), Refusal> {
    let key = key(asked.key)?;
    let body = json!({ "body": text(new.body)? });
    let opened = open(user, &state, &asked.url).await?;
    let writing = Writing::new(&opened).await?;
    let url = writing.url(&["discussions", id(&discussion)?, "notes"]);
    writing.once(&state, &key)?;
    let note = writing.post(&state, &key, url, body).await;
    let note: Note = note.map_err(|failure| writing.refusal(failure))?;
    Ok((StatusCode::CREATED, Json(note.comment(writing.me))))
}

async fn edit(
    user: User,
    State(state): State<AppState>,
    Path((discussion, comment)): Path<(String, String)>,
    Query(asked): Query<Asked>,
    Body(new): Body<Text>,
) -> Result<Json<Comment>, Refusal> {
    let body = json!({ "body": text(new.body)? });
    let opened = open(user, &state, &asked.url).await?;
    let writing = Writing::new(&opened).await?;
    let url = writing.url(&["discussions", id(&discussion)?, "notes", &note(&comment)?]);
    let note: Note = writing.write(Method::PUT, url, body).await?;
    Ok(Json(note.comment(writing.me)))
}

async fn delete(
    user: User,
    State(state): State<AppState>,
    Path((discussion, comment)): Path<(String, String)>,
    Query(asked): Query<Asked>,
) -> Result<StatusCode, Refusal> {
    let opened = open(user, &state, &asked.url).await?;
    let writing = Writing::new(&opened).await?;
    let comment = note(&comment)?;
    let url = writing.url(&["discussions", id(&discussion)?, "notes", &comment]);
    match opened.session.delete(url).await {
        Ok(()) => Ok(StatusCode::NO_CONTENT),
        Err(Failure::NotFound) => match writing.has(&comment).await {
            // It was gone already.
            Ok(false) => Ok(StatusCode::NO_CONTENT),
            Ok(true) => Err(gone()),
            Err(failure) => Err(writing.refusal(Failure::Unsure(failure.into()))),
        },
        Err(failure) => Err(writing.refusal(failure)),
    }
}

/// GitLab's ids are numbers and hashes. Anything else could name something else in its API.
fn id(id: &str) -> Result<&str, Refusal> {
    let possible = !id.is_empty() && id.bytes().all(|letter| letter.is_ascii_alphanumeric());
    possible.then_some(id).ok_or_else(gone)
}

/// The id of a comment, which is a number.
fn note(id: &str) -> Result<String, Refusal> {
    let id: u64 = id.parse().map_err(|_| Refusal::bad_form())?;
    Ok(id.to_string())
}

fn gone() -> Refusal {
    let error = "This comment isn’t there any more, or your account can’t see it.";
    Refusal::new(StatusCode::NOT_FOUND, error)
}

/// The key of a new comment. Without one, a repeated request couldn't be told from another comment.
fn key(key: Option<String>) -> Result<String, Refusal> {
    let key = key.filter(|key| (1..=100).contains(&key.len()));
    key.ok_or_else(Refusal::bad_form)
}

fn text(body: String) -> Result<String, Refusal> {
    let refuse = |error: &str| Err(Refusal::new(StatusCode::BAD_REQUEST, error));
    if body.trim().is_empty() {
        return refuse("A comment needs a text.");
    }
    if body.chars().count() > MAX_TEXT {
        return refuse("This comment is too long: GitLab takes up to a million characters.");
    }
    Ok(body)
}

/// A merge request that's about to be changed.
struct Writing<'a> {
    opened: &'a Opened<'a>,
    /// The user's id at the server.
    me: u64,
    merge_request: MergeRequest,
}

impl<'a> Writing<'a> {
    /// Nothing is written yet when this fails.
    async fn new(opened: &'a Opened<'a>) -> Result<Self, Refusal> {
        let merge_request = opened.url(&[]);
        let (me, merge_request) =
            tokio::try_join!(opened.session.user(), opened.session.get(&merge_request))
                .map_err(|failure| opened.refusal(failure))?;
        Ok(Self {
            opened,
            me: me.id,
            merge_request,
        })
    }

    /// By the project's id: GitLab takes no changes at the address a project had before it moved.
    fn url(&self, rest: &[&str]) -> Url {
        let project = self.merge_request.project_id.to_string();
        let iid = self.opened.at.iid.to_string();
        let parts = ["projects", &project, "merge_requests", &iid];
        self.opened.session.url(&[&parts, rest].concat())
    }

    /// Refuses a request that the browser repeated. The first one may have been carried out.
    fn once(&self, state: &AppState, key: &str) -> Result<(), Refusal> {
        match state.keys.take(self.me, key) {
            true => Ok(()),
            false => Err(Refusal::new(StatusCode::CONFLICT, "This was sent already.").unsure()),
        }
    }

    /// Writes a comment, whose key was taken. It's free again when the comment surely wasn't written.
    async fn post<T: serde::de::DeserializeOwned>(
        &self,
        state: &AppState,
        key: &str,
        url: Url,
        body: Value,
    ) -> Result<T, Failure> {
        let written = self.opened.session.write(Method::POST, url, body).await;
        if written
            .as_ref()
            .is_err_and(|failure| !matches!(failure, Failure::Unsure(_)))
        {
            state.keys.free(self.me, key);
        }
        written
    }

    /// Whether the comment is somewhere in the merge request, in any of its discussions.
    async fn has(&self, comment: &str) -> Result<bool, Failure> {
        let url = self.url(&["discussions"]);
        let threads: Vec<Thread> = self.opened.session.list(&url).await?;
        let mut notes = threads.iter().flat_map(|thread| &thread.notes);
        Ok(notes.any(|note| note.id.to_string() == comment))
    }

    async fn write<T: serde::de::DeserializeOwned>(
        &self,
        method: Method,
        url: Url,
        body: Value,
    ) -> Result<T, Refusal> {
        let written = self.opened.session.write(method, url, body).await;
        written.map_err(|failure| self.refusal(failure))
    }

    fn refusal(&self, failure: Failure) -> Refusal {
        match failure {
            // The merge request itself was there just now.
            Failure::NotFound => gone(),
            failure => self.opened.refusal(failure),
        }
    }

    fn read(&self, thread: Thread) -> Result<Discussion, Refusal> {
        let version = self.merge_request.version();
        let read = thread.discussion(self.me, &version);
        read.ok_or_else(|| self.refusal(Failure::Unsure(Failure::Nonsense.into())))
    }
}

impl Opened<'_> {
    async fn discussions(&self) -> Result<Discussions, Failure> {
        let session = &self.session;
        let (merge_request, project, threads) = (
            self.url(&[]),
            session.url(&["projects", &self.at.project]),
            self.url(&["discussions"]),
        );
        let (me, merge_request, project, threads) = tokio::try_join!(
            session.user(),
            session.get::<MergeRequest>(&merge_request),
            session.get::<Project>(&project),
            session.list::<Thread>(&threads),
        )?;
        let server = &self.server.address;
        let why_not = why_not(&merge_request, &project, address::short(server));
        let author = merge_request.author.as_ref().map(|author| author.id);
        let resolves = project.level() >= DEVELOPER || author == Some(me.id);
        let version = merge_request.version();
        let named = address::merge_request(&merge_request.web_url, server);
        let named = named.as_ref().unwrap_or(&self.at);
        Ok(Discussions {
            may: May {
                comment: why_not.is_none(),
                resolve: why_not.is_none() && resolves,
            },
            why_not,
            base: format!("{server}{}", named.project),
            discussions: threads
                .into_iter()
                .filter_map(|thread| thread.discussion(me.id, &version))
                .collect(),
            me: me.name,
        })
    }
}

/// Why the user can't comment, as GitLab decides it.
fn why_not(merge_request: &MergeRequest, project: &Project, server: &str) -> Option<String> {
    if project.archived {
        return Some(format!(
            "You can only read here: the project is archived at {server}."
        ));
    }
    let locked = merge_request.discussion_locked == Some(true);
    (locked && project.level() == 0).then(|| {
        format!("You can only read here: at {server}, only members of the project can comment.")
    })
}

#[derive(Deserialize)]
struct MergeRequest {
    project_id: u64,
    web_url: String,
    author: Option<Author>,
    diff_refs: Option<Commits>,
    discussion_locked: Option<bool>,
}

impl MergeRequest {
    fn version(&self) -> String {
        self.diff_refs
            .as_ref()
            .map_or_else(String::new, Commits::name)
    }
}

#[derive(Deserialize)]
struct Project {
    #[serde(default)]
    archived: bool,
    permissions: Option<Permissions>,
}

#[derive(Deserialize)]
struct Permissions {
    project_access: Option<Access>,
    group_access: Option<Access>,
}

#[derive(Deserialize)]
struct Access {
    access_level: u32,
}

impl Project {
    /// The user's access level, from the project or its groups. 0 for one who isn't a member.
    fn level(&self) -> u32 {
        let permissions = self.permissions.iter();
        let access = permissions.flat_map(|it| [&it.project_access, &it.group_access]);
        let levels = access.flatten().map(|access| access.access_level);
        levels.max().unwrap_or(0)
    }
}

#[derive(Deserialize)]
struct Author {
    id: u64,
    name: String,
}

#[derive(Deserialize)]
struct Thread {
    id: String,
    notes: Vec<Note>,
}

#[derive(Deserialize)]
struct Note {
    id: u64,
    #[serde(default)]
    system: bool,
    author: Option<Author>,
    body: String,
    created_at: String,
    #[serde(default)]
    resolvable: bool,
    #[serde(default)]
    resolved: bool,
    position: Option<Position>,
}

impl Note {
    fn comment(self, me: u64) -> Comment {
        Comment {
            id: self.id.to_string(),
            mine: self.author.as_ref().is_some_and(|author| author.id == me),
            author: self.author.map_or_else(String::new, |author| author.name),
            body: self.body,
            created_at: self.created_at,
        }
    }
}

impl Thread {
    /// None when it only has GitLab's own notes. `version` is the newest one.
    fn discussion(mut self, me: u64, version: &str) -> Option<Discussion> {
        self.notes.retain(|note| !note.system);
        let position = self.notes.first()?.position.clone();
        let mut place = position.and_then(Position::place);
        if let Some(place) = place.as_mut().filter(|place| place.version.is_empty()) {
            // GitLab doesn't say what its lines are counted in, so only the file is known.
            place.version = version.into();
            place.lines = None;
        }
        let place_in = place.as_ref().map(|place| place.version.as_str());
        let outdated = !version.is_empty() && place_in.is_some_and(|it| it != version);
        let mut resolvable = self.notes.iter().filter(|note| note.resolvable).peekable();
        Some(Discussion {
            id: self.id,
            outdated,
            place,
            resolvable: resolvable.peek().is_some(),
            resolved: resolvable.peek().is_some() && resolvable.all(|note| note.resolved),
            comments: self.notes.into_iter().map(|it| it.comment(me)).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_known_older_version_is_outdated() {
        let read = |sha: Value, version: &str| {
            let thread: Thread = serde_json::from_value(json!({ "id": "1", "notes": [{
                "id": 1, "body": "", "created_at": "",
                "position": {
                    "base_sha": sha, "start_sha": sha, "head_sha": sha,
                    "old_path": "a", "new_path": "a", "new_line": 3,
                },
            }] }))
            .unwrap();
            let read = thread.discussion(1, version).unwrap();
            let place = read.place.unwrap();
            (read.outdated, place.version, place.lines.is_some())
        };
        assert_eq!(read(json!("a"), "a-a-a"), (false, "a-a-a".into(), true));
        assert_eq!(read(json!("a"), "b-b-b"), (true, "a-a-a".into(), true));
        assert_eq!(read(json!("a"), ""), (false, "a-a-a".into(), true));
        assert_eq!(read(Value::Null, "b-b-b"), (false, "b-b-b".into(), false));
    }

    #[test]
    fn says_why_a_user_can_only_read() {
        let merge_request = |locked: Value| -> MergeRequest {
            serde_json::from_value(json!({
                "project_id": 1, "web_url": "", "discussion_locked": locked,
            }))
            .unwrap()
        };
        let project = |archived: bool, permissions: Value| -> Project {
            let project = json!({ "archived": archived, "permissions": permissions });
            serde_json::from_value(project).unwrap()
        };
        let group = json!({ "project_access": null, "group_access": { "access_level": 20 } });
        for (locked, archived, permissions, words) in [
            (Value::Null, false, Value::Null, None),
            (json!(true), false, group.clone(), None),
            (json!(true), false, Value::Null, Some("only members")),
            (Value::Null, true, group, Some("is archived")),
        ] {
            let project = project(archived, permissions);
            let why = why_not(&merge_request(locked), &project, "gitlab.example.com");
            assert_eq!(why.is_some(), words.is_some(), "{why:?}");
            assert!(why.unwrap_or_default().contains(words.unwrap_or_default()));
        }
    }
}
