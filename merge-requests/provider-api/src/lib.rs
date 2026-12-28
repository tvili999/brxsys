//! The contract of a package that gives the `merge-requests` viewer its merge requests: a review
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

/// The system sets it to the signed-in user's id.
pub const USER_HEADER: &str = "x-brxsys-user";
/// The system sets it on a call that a package makes for a user. Such a call must be refused.
pub const FOR_USER_HEADER: &str = "x-brxsys-for-user";

/// How long the viewer waits for [`PROVIDER_PATH`], which it asks of every provider.
pub const PROVIDER_TIMEOUT_SECS: u64 = 10;
/// How long it waits for the other two.
pub const TIMEOUT_SECS: u64 = 60;

/// What a provider is.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Provider {
    /// What people call it, as in "Open in GitLab".
    pub name: String,
    /// What the addresses it can handle start with, e.g. `https://gitlab.example.com/`.
    pub addresses: Vec<String>,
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

/// The body of every answer that isn't a success.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Error {
    /// A sentence for people, which the viewer shows.
    pub error: String,
    /// The user has to connect an account first: the path of the provider's page for it, e.g.
    /// `/connect?to=gitlab.example.com`. Together with a `403`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connect: Option<String>,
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
        let [_label, provider, review, files, error] = examples[..] else {
            panic!("{} examples", examples.len())
        };
        same::<Provider>(provider);
        same::<Review>(review);
        same::<Files>(files);
        same::<Error>(error);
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
