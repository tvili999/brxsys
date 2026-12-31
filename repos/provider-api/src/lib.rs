//! The contract of a package that gives the `repos` viewer its merge requests: a review
//! provider, e.g. for GitLab or GitHub. The README tells the whole of it, with what each part is in
//! those two, and why only the user's own calls are answered.

use serde::{Deserialize, Serialize};

/// The label of a review provider, set to [`VERSION`] in its manifest.
pub const LABEL: &str = "brxsys.review-provider";
pub const VERSION: &str = "1";

/// `GET` answers a [`Provider`].
pub const PROVIDER_PATH: &str = "/review/v1/provider";
/// `GET ?url=<address>` answers a [`Review`].
pub const REVIEW_PATH: &str = "/review/v1/review";
/// `GET ?url=<address>&version=<version>` answers [`Files`].
pub const FILES_PATH: &str = "/review/v1/files";
/// `GET ?url=<address>` answers [`Discussions`]. `POST` starts one from a [`NewDiscussion`], and
/// answers it as a [`Discussion`]. A `POST` must have a `&key=<key>` too: with one that was there already,
/// it isn't carried out, and the answer is an [`Error`] that's `unsure`.
pub const DISCUSSIONS_PATH: &str = "/review/v1/discussions";
/// `PUT` with a [`Resolve`] answers the [`Discussion`].
pub const DISCUSSION_PATH: &str = "/review/v1/discussions/{discussion}";
/// `POST` a [`Text`] to reply, with a `key` as for a new one. It answers the [`Comment`].
pub const COMMENTS_PATH: &str = "/review/v1/discussions/{discussion}/comments";
/// The user's own: `PUT` a [`Text`] to change it, which answers the [`Comment`], and `DELETE`.
pub const COMMENT_PATH: &str = "/review/v1/discussions/{discussion}/comments/{comment}";

pub const COMMITS_PATH: &str = "/review/v1/commits";
pub const COMMIT_PATH: &str = "/review/v1/commits/{commit}";
pub const COMMIT_FILES_PATH: &str = "/review/v1/commits/{commit}/files";

pub const MERGING_PATH: &str = "/review/v1/merging";
pub const MERGE_PATH: &str = "/review/v1/merge";
pub const REBASE_PATH: &str = "/review/v1/rebase";

pub const PROJECTS_PATH: &str = "/review/v1/projects";
pub const PROJECT_PATH: &str = "/review/v1/project";
pub const REVIEWS_PATH: &str = "/review/v1/reviews";

pub const REFS_PATH: &str = "/review/v1/project/refs";
pub const HISTORY_PATH: &str = "/review/v1/project/commits";
pub const PROJECT_COMMIT_PATH: &str = "/review/v1/project/commits/{commit}";
pub const PROJECT_COMMIT_FILES_PATH: &str = "/review/v1/project/commits/{commit}/files";

/// The system sets it to the signed-in user's id.
pub const USER_HEADER: &str = "x-brxsys-user";
/// The system sets it on a call that a package makes for a user. Such a call must be refused.
pub const FOR_USER_HEADER: &str = "x-brxsys-for-user";

/// How long the viewer waits for [`PROVIDER_PATH`], which it asks of every provider.
pub const PROVIDER_TIMEOUT_SECS: u64 = 10;
/// How long it waits for the others.
pub const TIMEOUT_SECS: u64 = 60;

/// What a provider is.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Provider {
    /// What people call it, as in "Open in GitLab".
    pub name: String,
    /// What the addresses it can handle start with, e.g. `https://gitlab.example.com/`.
    pub addresses: Vec<String>,
    #[serde(default)]
    pub projects: bool,
    #[serde(default)]
    pub reviews: bool,
    #[serde(default)]
    pub graph: bool,
    /// Whether it has the discussions too. Without them the viewer only shows the changes.
    #[serde(default)]
    pub discussions: bool,
    #[serde(default)]
    pub commits: bool,
    #[serde(default)]
    pub merging: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Projects {
    pub projects: Vec<Project>,
    #[serde(default)]
    pub more: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Project {
    pub name: String,
    pub group: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_reviews: Option<u32>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ListedState {
    Open,
    Merged,
    Closed,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Reviews {
    pub reviews: Vec<ListedReview>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ListedReview {
    pub title: String,
    pub number: String,
    pub state: State,
    pub author: String,
    pub source_branch: String,
    pub target_branch: String,
    pub url: String,
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comments: Option<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub from_fork: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Refs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_branch: Option<String>,
    pub branches: Vec<Ref>,
    pub tags: Vec<Ref>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Ref {
    pub name: String,
    pub commit: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct History {
    pub commits: Vec<ProjectCommit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ProjectCommit {
    #[serde(flatten)]
    pub commit: Commit,
    pub parents: Vec<String>,
    pub url: String,
}

/// A merge request, or whatever the provider's service calls it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Review {
    pub title: String,
    /// As it's written there, e.g. `!41` or `#41`.
    pub number: String,
    pub state: State,
    /// Who opened it, by the name people know them by.
    pub author: String,
    /// Where the changes are.
    pub source_branch: String,
    /// Where they're going.
    pub target_branch: String,
    /// Its own page, for people.
    pub url: String,
    /// Names the changes as they are now. It's another one whenever they change.
    pub version: String,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Open,
    Draft,
    Merged,
    Closed,
}

/// The changed files of one version of a review.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Files {
    /// The version they are from.
    pub version: String,
    pub files: Vec<File>,
    /// There are more, which the provider can't give.
    #[serde(default)]
    pub incomplete: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct File {
    /// The same as `new_path`, unless it was renamed.
    pub old_path: String,
    pub new_path: String,
    pub change: Change,
    /// How many lines were added. None when it isn't known, as for a file that's too large.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<u32>,
    /// In unified format, from the first `@@`. Empty when no line changed, as in an empty file or
    /// one that was only renamed. None together with `no_diff`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff: Option<String>,
    /// Why there's no `diff`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_diff: Option<NoDiff>,
    /// Made by a tool, such as a lock file. The viewer starts with it folded.
    #[serde(default)]
    pub generated: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Added,
    Deleted,
    /// Also when its lines changed too.
    Renamed,
    Changed,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NoDiff {
    Binary,
    TooLarge,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Commits {
    pub version: String,
    pub commits: Vec<Commit>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Commit {
    pub id: String,
    pub author: String,
    pub created_at: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<u32>,
}

/// Everything that was said about a review, oldest first.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Discussions {
    /// The name the user's comments are posted under.
    pub me: String,
    pub may: May,
    /// Why the user may not comment, as a sentence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why_not: Option<String>,
    /// What a relative address in a comment is under, e.g. `https://gitlab.example.com/group/project`.
    pub base: String,
    pub discussions: Vec<Discussion>,
}

/// What the user may do. The viewer offers only that.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct May {
    /// Also to change and delete their own comments.
    pub comment: bool,
    pub resolve: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Discussion {
    pub id: String,
    /// None when it's on the whole review.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<Place>,
    /// `place` is in an older version: the service didn't bring it to the newest one, mostly because
    /// its lines changed since.
    #[serde(default)]
    pub outdated: bool,
    /// Whether it can be resolved at all.
    pub resolvable: bool,
    pub resolved: bool,
    /// Oldest first, and there's always one.
    pub comments: Vec<Comment>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Comment {
    pub id: String,
    /// The name people know them by.
    pub author: String,
    /// The user wrote it.
    pub mine: bool,
    /// Markdown.
    pub body: String,
    /// In RFC 3339.
    pub created_at: String,
}

/// Where in the changes a discussion is.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Place {
    /// The version of the changes that the lines are counted in.
    pub version: String,
    pub old_path: String,
    pub new_path: String,
    /// None when it's on the whole file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<Lines>,
}

/// From one line to another, or twice the same one.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lines {
    pub start: Line,
    pub end: Line,
}

/// A line that didn't change can be named on either side.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    pub side: Side,
    /// Its number on that side, from 1.
    pub line: u32,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// Before the changes.
    Old,
    /// After them.
    New,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct NewDiscussion {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<Place>,
    pub body: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Text {
    pub body: String,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resolve {
    pub resolved: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Merging {
    pub version: String,
    pub state: State,
    pub me: String,
    pub may_merge: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked: Option<Blocked>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pipeline: Option<Pipeline>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub behind: Option<u32>,
    pub delete_branch: Choice,
    pub squash: Choice,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged: Option<Merged>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Blocked {
    pub why: Why,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    Behind,
    Rebasing,
    Checking,
    PipelineRunning,
    PipelineFailed,
    Conflicts,
    Draft,
    Other,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Pipeline {
    pub state: PipelineState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PipelineState {
    Running,
    Passed,
    Failed,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    pub on: bool,
    #[serde(default)]
    pub fixed: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Merged {
    pub by: String,
    pub at: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Merge {
    pub version: String,
    pub delete_branch: bool,
    pub squash: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Rebase {
    pub version: String,
}

/// The body of every answer that isn't a success.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Error {
    /// A sentence for people, which the viewer shows.
    pub error: String,
    /// The user has to connect an account first: the path of the provider's page for it, e.g.
    /// `/connect?to=gitlab.example.com`. Together with a `403`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connect: Option<String>,
    /// What was asked for may have been done anyway, as when the service didn't answer. The viewer
    /// then looks before it does it again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unsure: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub outdated: bool,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// The README's examples are what the types read and write.
    #[test]
    fn reads_and_writes_the_readmes_examples() {
        fn same<T: Serialize + for<'a> Deserialize<'a>>(example: &str) {
            let example: serde_json::Value = serde_json::from_str(example).unwrap();
            let read: T = serde_json::from_value(example.clone()).unwrap();
            assert_eq!(serde_json::to_value(read).unwrap(), example);
        }
        let readme = include_str!("../README.md");
        let examples: Vec<&str> = readme
            .split("```json\n")
            .skip(1)
            .map(|rest| rest.split("```").next().unwrap())
            .collect();
        let [
            _label,
            provider,
            review,
            files,
            commits,
            discussions,
            new,
            merging,
            merge,
            projects,
            project,
            reviews,
            refs,
            history,
            error,
        ] = examples[..]
        else {
            panic!("{} examples", examples.len())
        };
        same::<Provider>(provider);
        same::<Review>(review);
        same::<Files>(files);
        same::<Commits>(commits);
        same::<Discussions>(discussions);
        same::<NewDiscussion>(new);
        same::<Merging>(merging);
        same::<Merge>(merge);
        same::<Projects>(projects);
        same::<Project>(project);
        same::<Reviews>(reviews);
        same::<Refs>(refs);
        same::<History>(history);
        same::<Error>(error);
    }

    #[test]
    fn a_provider_that_says_nothing_of_projects_has_none() {
        let provider = json!({ "name": "Git", "addresses": [] });
        let provider: Provider = serde_json::from_value(provider).unwrap();
        assert!(!provider.projects);
    }

    #[test]
    fn a_provider_that_says_nothing_of_reviews_lists_none() {
        let provider = json!({ "name": "Git", "addresses": [] });
        let provider: Provider = serde_json::from_value(provider).unwrap();
        assert!(!provider.reviews);
    }

    #[test]
    fn a_provider_that_says_nothing_of_a_graph_has_none() {
        let provider = json!({ "name": "Git", "addresses": [] });
        let provider: Provider = serde_json::from_value(provider).unwrap();
        assert!(!provider.graph);
    }

    #[test]
    fn a_provider_that_says_nothing_of_commits_has_none() {
        let provider = json!({ "name": "Git", "addresses": [] });
        let provider: Provider = serde_json::from_value(provider).unwrap();
        assert!(!provider.commits);
    }

    #[test]
    fn a_provider_that_says_nothing_of_merging_cant_merge() {
        let provider = json!({ "name": "Git", "addresses": [] });
        let provider: Provider = serde_json::from_value(provider).unwrap();
        assert!(!provider.merging);
    }

    #[test]
    fn what_a_file_leaves_out_has_a_default() {
        let file: File = serde_json::from_value(json!({
            "old_path": "a.png", "new_path": "a.png", "change": "changed", "no_diff": "binary",
        }))
        .unwrap();
        assert_eq!((file.added, file.removed, file.diff), (None, None, None));
        assert_eq!(file.no_diff, Some(NoDiff::Binary));
        assert!(!file.generated);
    }
}
