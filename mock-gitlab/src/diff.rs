//! A file of a merge request with its changes, as Git shows them.

use std::ops::Range;

use similar::{ChangeTag, TextDiff};

/// Unchanged lines shown around a change.
const CONTEXT: usize = 3;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Added,
    Removed,
    Unchanged,
}

/// A line of the file, before or after the change.
#[derive(Clone)]
pub struct Line {
    pub kind: Kind,
    /// The line's number before and after the change. For the side an added or a removed line isn't
    /// on, it's the number of the next line there, as in GitLab's line codes.
    pub old: u32,
    pub new: u32,
    /// With its line break, which only the last line can lack.
    pub text: String,
}

impl Line {
    pub fn old_line(&self) -> Option<u32> {
        (self.kind != Kind::Added).then_some(self.old)
    }

    pub fn new_line(&self) -> Option<u32> {
        (self.kind != Kind::Removed).then_some(self.new)
    }
}

/// Every line of both sides, also those far from any change.
pub fn lines(old: &str, new: &str) -> Vec<Line> {
    let (mut old_line, mut new_line) = (1, 1);
    TextDiff::from_lines(old, new)
        .iter_all_changes()
        .map(|change| {
            let (kind, old_step, new_step) = match change.tag() {
                ChangeTag::Insert => (Kind::Added, 0, 1),
                ChangeTag::Delete => (Kind::Removed, 1, 0),
                ChangeTag::Equal => (Kind::Unchanged, 1, 1),
            };
            let line = Line {
                kind,
                old: old_line,
                new: new_line,
                text: change.value().to_owned(),
            };
            old_line += old_step;
            new_line += new_step;
            line
        })
        .collect()
}

/// The parts of the file that a diff shows: the changes with the lines around them.
pub fn hunks(lines: &[Line]) -> Vec<Range<usize>> {
    hunks_with(lines, |at| lines[at].kind != Kind::Unchanged)
}

/// The parts with the lines that `shown` picks by their index, and the lines around them.
pub fn hunks_with(lines: &[Line], shown: impl Fn(usize) -> bool) -> Vec<Range<usize>> {
    let mut hunks: Vec<Range<usize>> = Vec::new();
    for at in (0..lines.len()).filter(|&at| shown(at)) {
        let from = at.saturating_sub(CONTEXT);
        let to = (at + CONTEXT + 1).min(lines.len());
        match hunks.last_mut() {
            Some(last) if from <= last.end => last.end = to,
            _ => hunks.push(from..to),
        }
    }
    hunks
}

/// The `@@ -1,3 +1,4 @@` of a hunk, which mustn't be empty.
pub fn hunk_header(hunk: &[Line]) -> String {
    let side = |first: u32, count: usize| match count {
        // Git names the line before it when a side has none.
        0 => format!("{},0", first - 1),
        1 => first.to_string(),
        _ => format!("{first},{count}"),
    };
    let old = hunk.iter().filter(|line| line.old_line().is_some()).count();
    let new = hunk.iter().filter(|line| line.new_line().is_some()).count();
    format!(
        "@@ -{} +{} @@",
        side(hunk[0].old, old),
        side(hunk[0].new, new)
    )
}

#[derive(Clone, Copy, PartialEq)]
pub enum Content {
    Text,
    Binary,
    /// GitLab leaves the diff out: for good when it's too large, or until it's asked for when the
    /// diffs before it were already a lot.
    TooLarge,
    Collapsed,
}

#[derive(Clone)]
pub struct File {
    pub old_path: String,
    pub new_path: String,
    /// The text before and after. `None` when the file isn't there then.
    pub old: Option<String>,
    pub new: Option<String>,
    pub content: Content,
    pub generated: bool,
    pub lines: Vec<Line>,
}

impl File {
    pub fn new(path: &str, old: Option<&str>, new: Option<&str>) -> Self {
        Self {
            old_path: path.to_owned(),
            new_path: path.to_owned(),
            old: old.map(str::to_owned),
            new: new.map(str::to_owned),
            content: Content::Text,
            generated: false,
            lines: lines(old.unwrap_or_default(), new.unwrap_or_default()),
        }
    }

    /// The same file with another text after the change.
    pub fn with_new(&self, new: Option<String>) -> Self {
        Self {
            lines: lines(
                self.old.as_deref().unwrap_or_default(),
                new.as_deref().unwrap_or_default(),
            ),
            new,
            ..self.clone()
        }
    }

    pub fn renamed_from(self, old_path: &str) -> Self {
        Self {
            old_path: old_path.to_owned(),
            ..self
        }
    }

    pub fn generated(self) -> Self {
        Self {
            generated: true,
            ..self
        }
    }

    pub fn content(self, content: Content) -> Self {
        Self { content, ..self }
    }

    /// The diff as the API gives it. With `headers` it starts with the file names, as Git's does.
    pub fn diff(&self, headers: bool) -> String {
        let name = |side: &str, path: &str, there: bool| match there {
            true => format!("{side}/{path}"),
            false => "/dev/null".to_owned(),
        };
        let old = name("a", &self.old_path, self.old.is_some());
        let new = name("b", &self.new_path, self.new.is_some());
        match self.content {
            Content::TooLarge | Content::Collapsed => return String::new(),
            Content::Binary => return format!("Binary files {old} and {new} differ\n"),
            Content::Text => {}
        }
        let hunks = hunks(&self.lines);
        let mut diff = String::new();
        if headers && !hunks.is_empty() {
            diff += &format!("--- {old}\n+++ {new}\n");
        }
        for hunk in hunks {
            let hunk = &self.lines[hunk];
            diff += &hunk_header(hunk);
            diff.push('\n');
            for line in hunk {
                diff.push(match line.kind {
                    Kind::Added => '+',
                    Kind::Removed => '-',
                    Kind::Unchanged => ' ',
                });
                diff += &line.text;
                if !line.text.ends_with('\n') {
                    diff += "\n\\ No newline at end of file\n";
                }
            }
        }
        diff
    }
}

pub fn between(before: &[File], after: &[File]) -> Vec<File> {
    let same_file =
        |a: &File, b: &File| a.old_path == b.old_path && a.old.is_some() == b.old.is_some();
    let mut changes = Vec::new();
    for file in after {
        match before.iter().find(|it| same_file(it, file)) {
            None => changes.push(file.clone()),
            Some(earlier) if earlier.new == file.new && earlier.new_path == file.new_path => {}
            Some(earlier) => changes.push(continued(earlier, file)),
        }
    }
    for file in before {
        if !after.iter().any(|it| same_file(it, file)) {
            changes.push(undone(file));
        }
    }
    changes
}

fn continued(earlier: &File, file: &File) -> File {
    let next = File::new(&file.new_path, earlier.new.as_deref(), file.new.as_deref());
    let next = File {
        generated: file.generated,
        ..next.content(file.content)
    };
    match earlier.new {
        Some(_) => next.renamed_from(&earlier.new_path),
        None => next,
    }
}

fn undone(file: &File) -> File {
    let back = File::new(&file.old_path, file.new.as_deref(), file.old.as_deref());
    let back = File {
        generated: file.generated,
        ..back.content(file.content)
    };
    match file.new {
        Some(_) => back.renamed_from(&file.new_path),
        None => back,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbered(count: u32) -> String {
        (1..=count).map(|line| format!("{line}\n")).collect()
    }

    #[test]
    fn diffs_are_as_gits() {
        let new = numbered(30).replace("\n5\n", "\nfive\n") + "31";
        let file = File::new("a.txt", Some(&numbered(30)), Some(&new));
        assert_eq!(
            file.diff(false),
            "@@ -2,7 +2,7 @@\n 2\n 3\n 4\n-5\n+five\n 6\n 7\n 8\n\
             @@ -28,3 +28,4 @@\n 28\n 29\n 30\n+31\n\\ No newline at end of file\n"
        );
        assert!(file.diff(true).starts_with("--- a/a.txt\n+++ b/a.txt\n@@"));
    }

    #[test]
    fn added_and_deleted_files_have_one_side() {
        let added = File::new("a", None, Some("x\ny\n"));
        assert_eq!(added.diff(false), "@@ -0,0 +1,2 @@\n+x\n+y\n");
        assert!(added.diff(true).starts_with("--- /dev/null\n+++ b/a\n"));
        let deleted = File::new("a", Some("x\n"), None);
        assert_eq!(deleted.diff(false), "@@ -1 +0,0 @@\n-x\n");
    }

    #[test]
    fn changes_near_each_other_are_in_one_hunk() {
        let near = numbered(20).replace("\n5\n", "\n").replace("\n12\n", "\n");
        let lines = lines(&numbered(20), &near);
        let hunks = hunks(&lines);
        assert_eq!((hunks.len(), hunks[0].clone()), (1, 1..15));
    }

    #[test]
    fn changes_between_two_states_go_on_from_the_first() {
        let first = [
            File::new("a", Some("1\n"), Some("2\n")),
            File::new("b", None, Some("x\n")),
            File::new("same", None, Some("same\n")),
            File::new("c", Some("old\n"), None),
        ];
        let second = [
            File::new("moved", Some("1\n"), Some("3\n")).renamed_from("a"),
            File::new("same", None, Some("same\n")),
        ];
        let changes: Vec<_> = between(&first, &second)
            .into_iter()
            .map(|file| (file.old_path, file.old, file.new_path, file.new))
            .collect();
        let text = |text: &str| Some(text.to_owned());
        assert_eq!(
            changes,
            [
                ("a".into(), text("2\n"), "moved".into(), text("3\n")),
                ("b".into(), text("x\n"), "b".into(), None),
                ("c".into(), None, "c".into(), text("old\n")),
            ]
        );
    }
}
