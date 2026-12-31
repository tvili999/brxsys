//! Places in the changes, between the provider API's form and GitLab's `position`. GitLab wants both
//! numbers of a line that didn't change, which the API names by one of them, so the other one is
//! found in the file's diff.

use brxsys_review_provider_api::{Line, Lines, Place, Side};
use serde::Deserialize;
use serde_json::{Value, json};
use sha1::{Digest, Sha1};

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

/// The `position` of a new comment, or None when its lines aren't in the file. `diff` is the file's,
/// from its first `@@`. Without one, a line's other number can't be known.
pub fn position(place: &Place, commits: &Commits, diff: Option<&str>) -> Option<Value> {
    let mut position = json!({
        "position_type": "file",
        "base_sha": commits.base_sha,
        "start_sha": commits.start_sha,
        "head_sha": commits.head_sha,
        "old_path": place.old_path,
        "new_path": place.new_path,
    });
    let Some(Lines { start, end }) = place.lines else {
        return Some(position);
    };
    let diff = diff?;
    let (mut start, mut end) = (Spot::find(diff, start)?, Spot::find(diff, end)?);
    if start.order() > end.order() {
        std::mem::swap(&mut start, &mut end);
    }
    position["position_type"] = "text".into();
    position["old_line"] = json!(end.old_line());
    position["new_line"] = json!(end.new_line());
    if start != end {
        let file: String = Sha1::digest(&place.new_path)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        position["line_range"] = json!({ "start": start.end(&file), "end": end.end(&file) });
    }
    Some(position)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Added,
    Removed,
    Unchanged,
}

/// A line with its numbers before and after the change. On the side where it isn't, it's the number
/// of the next line there, as in GitLab's line codes.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Spot {
    kind: Kind,
    old: u32,
    new: u32,
}

impl Spot {
    fn old_line(self) -> Option<u32> {
        (self.kind != Kind::Added).then_some(self.old)
    }

    fn new_line(self) -> Option<u32> {
        (self.kind != Kind::Removed).then_some(self.new)
    }

    /// Grows from line to line. The sum of the numbers can be more than one of them can hold.
    fn order(self) -> u64 {
        u64::from(self.old) + u64::from(self.new)
    }

    fn end(self, file: &str) -> Value {
        json!({
            "line_code": format!("{file}_{}_{}", self.old, self.new),
            "type": match self.kind {
                Kind::Added => Some("new"),
                Kind::Removed => Some("old"),
                Kind::Unchanged => None,
            },
            "old_line": self.old_line(),
            "new_line": self.new_line(),
        })
    }

    fn is(self, line: Line) -> bool {
        let number = match line.side {
            Side::Old => self.old_line(),
            Side::New => self.new_line(),
        };
        number == Some(line.line)
    }

    /// Finds the line, also between the parts that the diff shows, where nothing changed.
    fn find(diff: &str, line: Line) -> Option<Self> {
        let mut next = Self {
            kind: Kind::Unchanged,
            old: 1,
            new: 1,
        };
        let unshown = |from: Self| {
            let first = match line.side {
                Side::Old => from.old,
                Side::New => from.new,
            };
            let on = line.line.checked_sub(first)?;
            Some(Self {
                old: from.old.checked_add(on)?,
                new: from.new.checked_add(on)?,
                ..from
            })
        };
        for text in diff.lines() {
            if let Some((old, new)) = hunk(text) {
                if let Some(found) = unshown(next).filter(|it| it.old < old && it.new < new) {
                    return Some(found);
                }
                (next.old, next.new) = (old, new);
                continue;
            }
            let kind = match text.as_bytes().first() {
                Some(b'+') => Kind::Added,
                Some(b'-') => Kind::Removed,
                Some(b'\\') => continue,
                _ => Kind::Unchanged,
            };
            let found = Self { kind, ..next };
            if found.is(line) {
                return Some(found);
            }
            next.old += u32::from(kind != Kind::Added);
            next.new += u32::from(kind != Kind::Removed);
        }
        unshown(next)
    }
}

/// The numbers of the first lines in `@@ -80,9 +80,21 @@`.
fn hunk(text: &str) -> Option<(u32, u32)> {
    let mut sides = text.strip_prefix("@@ -")?.split(' ');
    let first = |side: &str| -> Option<u32> {
        let (line, count) = side.split_once(',').unwrap_or((side, "1"));
        // A side without lines names the one before.
        Some(line.parse::<u32>().ok()? + u32::from(count == "0"))
    };
    let old = first(sides.next()?)?;
    Some((old, first(sides.next()?.strip_prefix('+')?)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIFF: &str = "@@ -10,4 +10,5 @@ fn a() {\n a\n-b\n-c\n+d\n+e\n+f\n g\n\\ No newline\n\
                        @@ -30 +31,2 @@\n h\n+i\n";

    fn at(side: Side, line: u32) -> Line {
        Line { side, line }
    }

    fn place(start: Line, end: Line) -> Place {
        Place {
            version: "b-s-h".into(),
            old_path: "a.rs".into(),
            new_path: "a.rs".into(),
            lines: Some(Lines { start, end }),
        }
    }

    fn commits() -> Commits {
        let sha = |text: &str| Some(text.to_owned());
        Commits {
            base_sha: sha("b"),
            start_sha: sha("s"),
            head_sha: sha("h"),
        }
    }

    #[test]
    fn finds_both_numbers_of_every_kind_of_line() {
        use Kind::*;
        use Side::*;
        for (line, kind, old, new) in [
            (at(New, 10), Unchanged, 10, 10),
            (at(Old, 10), Unchanged, 10, 10),
            (at(Old, 12), Removed, 12, 11),
            (at(New, 12), Added, 13, 12),
            (at(Old, 13), Unchanged, 13, 14),
            (at(New, 32), Added, 31, 32),
            // Not in the diff: before it, between its parts and after it.
            (at(New, 3), Unchanged, 3, 3),
            (at(Old, 20), Unchanged, 20, 21),
            (at(New, 21), Unchanged, 20, 21),
            (at(New, 40), Unchanged, 38, 40),
        ] {
            let found = Spot::find(DIFF, line);
            assert_eq!(found, Some(Spot { kind, old, new }), "{line:?}");
        }
        assert_eq!(Spot::find(DIFF, at(New, 0)), None);
        let added = "@@ -0,0 +1,2 @@\n+a\n+b\n";
        let second = Spot::find(added, at(New, 2)).unwrap();
        assert_eq!((second.kind, second.old, second.new), (Added, 1, 2));
    }

    #[test]
    fn a_place_becomes_a_position_and_comes_back() {
        use Side::*;
        for (start, end) in [
            (at(New, 12), at(New, 12)),
            (at(Old, 11), at(Old, 11)),
            (at(New, 14), at(New, 14)),
            (at(Old, 11), at(New, 13)),
            (at(New, 10), at(New, 21)),
        ] {
            let asked = place(start, end);
            let position = position(&asked, &commits(), Some(DIFF)).unwrap();
            assert_eq!(position["line_range"].is_null(), start == end);
            let back: Position = serde_json::from_value(position).unwrap();
            assert_eq!(back.place(), Some(asked));
        }
        // An unchanged line's other name, and the wrong way round.
        let turned = position(&place(at(New, 13), at(Old, 10)), &commits(), Some(DIFF)).unwrap();
        assert_eq!(
            (&turned["old_line"], &turned["new_line"]),
            (&Value::Null, &json!(13))
        );
        assert_eq!(turned["line_range"]["start"]["new_line"], 10);

        let whole = Place {
            lines: None,
            ..place(at(New, 1), at(New, 1))
        };
        let position = position(&whole, &commits(), None).unwrap();
        assert_eq!(position["position_type"], "file");
        let back: Position = serde_json::from_value(position).unwrap();
        assert_eq!(back.place(), Some(whole));
        assert!(super::position(&place(at(New, 1), at(New, 1)), &commits(), None).is_none());
    }

    #[test]
    fn takes_the_highest_numbers() {
        let last = at(Side::New, u32::MAX);
        for start in [at(Side::New, 1), last] {
            let position = position(&place(start, last), &commits(), Some("")).unwrap();
            assert_eq!(position["new_line"], u32::MAX);
        }
        // Its number on the other side would be too high.
        assert_eq!(Spot::find(DIFF, at(Side::Old, u32::MAX)), None);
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
