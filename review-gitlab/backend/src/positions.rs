//! Places in the changes, from GitLab's `position` to the provider API's form.

use brxsys_review_provider_api::{Line, Lines, Place, Side};
use serde::Deserialize;

use crate::reviews::Commits;

/// Where GitLab says a comment is.
#[derive(Clone, Deserialize)]
pub struct Position {
    #[serde(flatten)]
    commits: Commits,
    old_path: Option<String>,
    new_path: Option<String>,
    old_line: Option<u32>,
    new_line: Option<u32>,
    line_range: Option<Range>,
}

#[derive(Clone, Deserialize)]
struct Range {
    start: End,
    end: End,
}

#[derive(Clone, Deserialize)]
struct End {
    line_code: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    old_line: Option<u32>,
    new_line: Option<u32>,
}

/// A line that has a number after the change is named by that one.
fn named(old: Option<u32>, new: Option<u32>) -> Option<Line> {
    let on = |side| move |line| Line { side, line };
    new.map(on(Side::New)).or(old.map(on(Side::Old)))
}

impl End {
    fn line(&self) -> Option<Line> {
        named(self.old_line, self.new_line).or_else(|| {
            // Older comments have only the code: the file's hash and both numbers.
            let mut numbers = self.line_code.as_ref()?.rsplit('_');
            let (new, old) = (numbers.next()?.parse().ok(), numbers.next()?.parse().ok());
            match self.kind.as_deref() {
                Some("old") => named(old, None),
                _ => named(None, new),
            }
        })
    }
}

impl Position {
    pub fn version(&self) -> String {
        self.commits.name()
    }

    /// None when it doesn't name a file.
    pub fn place(self) -> Option<Place> {
        let version = self.version();
        let last = named(self.old_line, self.new_line);
        let range = self
            .line_range
            .and_then(|range| Some((range.start.line()?, range.end.line()?)));
        let lines = last.map(|last| range.unwrap_or((last, last)));
        let new_path = self.new_path.or_else(|| self.old_path.clone())?;
        Some(Place {
            version,
            old_path: self.old_path.unwrap_or_else(|| new_path.clone()),
            new_path,
            lines: lines.map(|(start, end)| Lines { start, end }),
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn at(side: Side, line: u32) -> Line {
        Line { side, line }
    }

    #[test]
    fn reads_the_ranges_of_older_comments() {
        let position: Position = serde_json::from_value(json!({
            "base_sha": null, "start_sha": null, "head_sha": null,
            "old_path": "a.rs", "new_path": "a.rs", "old_line": null, "new_line": 13,
            "line_range": {
                "start": { "line_code": "0a_11_11", "type": "old" },
                "end": { "line_code": "0a_13_13", "type": "new" },
            },
        }))
        .unwrap();
        let lines = position.place().unwrap().lines.unwrap();
        assert_eq!(
            (lines.start, lines.end),
            (at(Side::Old, 11), at(Side::New, 13))
        );
    }
}
