//! The discussions of the provider API: what was said about a merge request, and what the user may
//! do. It's asked for with the user's own token.

use axum::{Json, Router, extract::State, routing::get};
use brxsys_review_provider_api::{Comment, DISCUSSIONS_PATH, Discussion, Discussions, May};
use serde::Deserialize;

use crate::{
    AppState, address,
    error::{Query, Refusal},
    gitlab::Failure,
    positions::Position,
    reviews::{Asked, Commits, Opened, open},
    user::User,
};

/// The access level from which users resolve everyone's discussions.
const DEVELOPER: u32 = 30;

pub fn router() -> Router<AppState> {
    Router::new().route(DISCUSSIONS_PATH, get(list))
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
    use serde_json::{Value, json};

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
                "web_url": "", "discussion_locked": locked,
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
