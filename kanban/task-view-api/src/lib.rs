//! The contract of a package that adds tabs to the kanban's tasks: what it lists, and the limits the
//! kanban holds it to. The README tells the whole of it, with the page's side.

use serde::{Deserialize, Serialize};

/// The label of a package with task views, set to [`VERSION`] in its manifest.
pub const LABEL: &str = "brxsys.task-view";
pub const VERSION: &str = "1";
/// `GET` answers the package's views, a list of [`TaskView`]. Not secret: the kanban asks as nobody.
pub const VIEWS_PATH: &str = "/task-view/v1/views";

/// How long the package has to answer.
pub const LIST_TIMEOUT_SECS: u64 = 3;
/// The biggest answer that's read.
pub const MAX_ANSWER_BYTES: usize = 64 * 1024;
/// How many views a package can have. More are left out.
pub const MAX_VIEWS: usize = 10;
pub const MAX_NEEDS: usize = 10;
/// In characters.
pub const MAX_NAME: usize = 64;
pub const MAX_TITLE: usize = 40;
pub const MAX_PATH: usize = 500;

/// A page of the package, shown as a tab of the tasks that have what it needs.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct TaskView {
    /// Names it in addresses, so it should stay the same: a-z, 0-9, `-` and `_`.
    pub name: String,
    /// What the tab says.
    pub title: String,
    /// One of the icons in the README; any other gets a default.
    #[serde(default)]
    pub icon: String,
    /// The page in the package, e.g. `/task`; see [`valid_path`].
    pub path: String,
    /// The metadata a task must have for the tab to be there. Empty: every task has it.
    #[serde(default)]
    pub needs: Vec<String>,
    /// While the tab is open, it has the whole page.
    #[serde(default)]
    pub wide: bool,
}

impl TaskView {
    /// Why the kanban leaves the view out, if it does.
    pub fn problem(&self) -> Option<&'static str> {
        if !valid_name(&self.name) {
            Some("its name must be 1 to 64 characters of a-z, 0-9, “-” and “_”")
        } else if !valid_title(&self.title) {
            Some("its title must be 1 to 40 characters on one line")
        } else if !valid_path(&self.path) {
            Some("its path must be one of a page in the package, such as /task")
        } else if self.needs.len() > MAX_NEEDS || !self.needs.iter().all(|name| valid_need(name)) {
            Some("it must need at most 10 names that metadata can have")
        } else {
            None
        }
    }
}

fn is_name_char(c: char) -> bool {
    matches!(c, 'a'..='z' | '0'..='9' | '-' | '_')
}

pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= MAX_NAME && name.chars().all(is_name_char)
}

fn valid_title(title: &str) -> bool {
    !title.trim().is_empty()
        && title.chars().count() <= MAX_TITLE
        && !title.chars().any(char::is_control)
}

/// Whether a task's metadata can have the name.
fn valid_need(name: &str) -> bool {
    !matches!(name, "" | "." | "..")
        && name.len() <= MAX_NAME
        && name.chars().all(|c| is_name_char(c) || c == '.')
}

/// Whether `path` stays in the package once a browser resolves it after `/pkg/<package>`: absolute,
/// with no way up (`..`, also as `%2e%2e`), no other host (`//`), and nothing a browser would drop
/// or change on the way, such as a tab or a backslash.
pub fn valid_path(path: &str) -> bool {
    let end = path.find(['?', '#']).unwrap_or(path.len());
    let dots = |segment: &str| {
        let segment = segment.to_ascii_lowercase().replace("%2e", ".");
        segment == "." || segment == ".."
    };
    path.len() <= MAX_PATH
        && path.starts_with('/')
        && path.chars().all(|c| c.is_ascii_graphic() && c != '\\')
        && !path[..end].contains("//")
        && !path[..end].split('/').any(dots)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_path_stays_in_the_package() {
        for path in ["/", "/task", "/a/b.html?x=../y#/z//", "/a..b/...", "/%20"] {
            assert!(valid_path(path), "{path}");
        }
        for path in [
            "",
            "task",
            "//evil.example/",
            "/a//b",
            "/..",
            "/../agent/",
            "/a/../../agent",
            "/%2e%2E/agent/",
            "/.%2e?x",
            "/./a",
            "/\\evil.example",
            "/.\t./agent",
            "/a b",
            "/é",
            "https://evil.example/",
            "javascript:alert(1)",
        ] {
            assert!(!valid_path(path), "{path}");
        }
        assert!(!valid_path(&format!("/{}", "a".repeat(MAX_PATH))));
    }

    #[test]
    fn checks_a_view() {
        let view = |changes: serde_json::Value| {
            let mut view = json!({ "name": "review", "title": "Changes", "path": "/task" });
            view.as_object_mut()
                .unwrap()
                .extend(changes.as_object().unwrap().clone());
            serde_json::from_value::<TaskView>(view).unwrap()
        };
        // What's left out has a default, and what's unknown doesn't matter.
        let least = view(json!({ "later": 1 }));
        assert_eq!(least.problem(), None);
        assert!(least.needs.is_empty() && !least.wide);
        assert_eq!(view(json!({ "needs": ["mr", "a.b_c-1"] })).problem(), None);
        for wrong in [
            json!({ "name": "" }),
            json!({ "name": "a/b" }),
            json!({ "name": "Review" }),
            json!({ "title": " " }),
            json!({ "title": "a\nb" }),
            json!({ "title": "x".repeat(41) }),
            json!({ "path": "/../agent/" }),
            json!({ "needs": ["MR"] }),
            json!({ "needs": [".."] }),
            json!({ "needs": vec!["a"; 11] }),
        ] {
            assert!(view(wrong.clone()).problem().is_some(), "{wrong}");
        }
    }
}
