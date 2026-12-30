//! What the mock GitLab has. All of it is in memory.

use chrono::{DateTime, NaiveDate, SecondsFormat, Utc};
use serde::Serialize;
use serde_json::{Value, json};
use sha1::{Digest, Sha1};

use crate::{
    diff::File,
    discussions::Discussion,
    merging::MergeSettings,
    pipelines::Pipeline,
    rebasing::Rebase,
    repository::{DEFAULT_BRANCH, Person, Repository, Signature},
};

pub type Time = DateTime<Utc>;

/// Access levels.
pub const DEVELOPER: u8 = 30;
pub const MAINTAINER: u8 = 40;

/// A time as GitLab writes it.
pub fn time(at: Time) -> String {
    at.to_rfc3339_opts(SecondsFormat::Millis, true)
}

pub struct Gitlab {
    pub users: Vec<User>,
    pub tokens: Vec<Token>,
    pub projects: Vec<Project>,
    pub merge_requests: Vec<MergeRequest>,
    /// Goes up with every change, so that the page knows when to read again.
    pub revision: u64,
    /// The newest id given to anything that was added.
    pub last_id: u64,
}

pub struct User {
    pub id: u64,
    pub username: &'static str,
    pub name: &'static str,
    pub created_at: Time,
}

/// A personal access token.
pub struct Token {
    pub id: u64,
    pub value: &'static str,
    pub name: &'static str,
    pub user: u64,
    pub scopes: &'static [&'static str],
    pub created_at: Time,
    pub expires_at: NaiveDate,
    pub revoked: bool,
}

pub struct Project {
    pub id: u64,
    /// With its groups, e.g. `example/platform/shop`.
    pub path: String,
    pub former_paths: Vec<String>,
    /// Anyone can read a public project, also without a token.
    pub public: bool,
    /// Users with their access level.
    pub members: Vec<(u64, u8)>,
    pub description: &'static str,
    pub created_at: Time,
    pub repository: Repository,
    pub merging: MergeSettings,
}

pub struct MergeRequest {
    pub id: u64,
    pub iid: u64,
    pub project: u64,
    pub title: String,
    pub description: &'static str,
    /// `opened`, `closed` or `merged`.
    pub state: &'static str,
    pub draft: bool,
    /// Only members of the project can comment.
    pub locked: bool,
    pub author: u64,
    pub source_branch: String,
    pub merged: Option<Merged>,
    pub rebase: Option<Rebase>,
    pub merge_error: Option<&'static str>,
    pub squash: Option<bool>,
    pub remove_source_branch: Option<bool>,
    pub made_to_conflict: bool,
    pub made_merge_status: Option<String>,
    pub created_at: Time,
    pub updated_at: Time,
    /// Oldest first, and there's always one.
    pub versions: Vec<Version>,
    /// Oldest first.
    pub discussions: Vec<Discussion>,
}

/// What the merge request was after a push.
pub struct Version {
    pub id: u64,
    pub refs: DiffRefs,
    pub created_at: Time,
    pub files: Vec<File>,
    pub pipeline: Option<Pipeline>,
}

pub struct Merged {
    pub by: u64,
    pub at: Time,
    pub merge_commit: Option<String>,
    pub squash_commit: Option<String>,
}

/// The commits a diff is between: `base` is where the branch started, `start` where the target
/// branch was, and `head` the newest commit.
#[derive(Clone, PartialEq, Serialize)]
pub struct DiffRefs {
    #[serde(rename = "base_sha")]
    pub base: String,
    #[serde(rename = "head_sha")]
    pub head: String,
    #[serde(rename = "start_sha")]
    pub start: String,
}

impl MergeRequest {
    pub fn latest(&self) -> &Version {
        self.versions.last().expect("there's always a version")
    }

    pub fn latest_mut(&mut self) -> &mut Version {
        self.versions.last_mut().expect("there's always a version")
    }

    pub fn merge_message(&self, project: &str) -> String {
        format!(
            "Merge branch '{}' into '{DEFAULT_BRANCH}'\n\n{}\n\nSee merge request {project}!{}",
            self.source_branch, self.title, self.iid
        )
    }
}

/// The SHA-1 of a text: file names in line codes, and the made-up commits.
pub fn sha(text: &str) -> String {
    Sha1::digest(text)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

impl User {
    pub fn person(&self) -> Person {
        Person {
            name: self.name.to_owned(),
            email: format!("{}@example.com", self.username),
        }
    }
}

impl Project {
    pub fn last_activity_at(&self) -> Time {
        let newest = self.repository.newest_commit_at();
        newest.map_or(self.created_at, |at| at.max(self.created_at))
    }
}

impl Token {
    pub fn expired(&self) -> bool {
        self.expires_at <= Utc::now().date_naive()
    }
}

impl Gitlab {
    /// A user that's known to exist.
    pub fn user(&self, id: u64) -> &User {
        self.users
            .iter()
            .find(|user| user.id == id)
            .expect("ids come from the data")
    }

    pub fn project(&self, id: u64) -> &Project {
        self.projects
            .iter()
            .find(|project| project.id == id)
            .expect("ids come from the data")
    }

    pub fn repository_mut(&mut self, project: u64) -> &mut Repository {
        let mut projects = self.projects.iter_mut();
        let project = projects.find(|it| it.id == project);
        &mut project.expect("ids come from the data").repository
    }

    pub fn try_merging(&mut self, at: usize) {
        let merge_request = &self.merge_requests[at];
        let version = merge_request.latest();
        let has_changes = !version.files.is_empty();
        if merge_request.state != "opened" || !has_changes || merge_request.made_to_conflict {
            return;
        }
        let project = self.project(merge_request.project);
        let repository = &project.repository;
        let target = &repository.branches[DEFAULT_BRANCH];
        let Some(changes) = repository.changes_onto(target, &version.files) else {
            return;
        };
        let parents = vec![target.clone(), version.refs.head.clone()];
        let message = merge_request.merge_message(&project.path);
        let newest = repository.newest_commit_at();
        let at = newest.map_or(merge_request.updated_at, |newest| {
            newest.max(merge_request.updated_at)
        });
        let signature = Signature::by(self.user(merge_request.author).person(), at);
        let project = merge_request.project;
        self.repository_mut(project)
            .add_unreferenced(parents, &message, signature, changes);
    }

    /// The user as they're shown in other things, e.g. a note's author. `url` is the mock's.
    pub fn user_json(&self, id: u64, url: &str) -> Value {
        let user = self.user(id);
        json!({
            "id": user.id,
            "username": user.username,
            "public_email": "",
            "name": user.name,
            "state": "active",
            "locked": false,
            "avatar_url": null,
            "web_url": format!("{url}/{}", user.username),
        })
    }
}
