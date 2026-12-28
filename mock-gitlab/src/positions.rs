//! Where in a diff a comment is.

use serde::Serialize;

use crate::{
    diff::{self, File, Kind, Line},
    error::{ApiError, ApiResult},
    model::{DiffRefs, MergeRequest, Version, sha},
    params::Params,
};

#[derive(Clone, Serialize)]
pub struct Position {
    /// Those of the version the comment is on. When they aren't the merge request's any more, the
    /// comment is outdated.
    #[serde(flatten)]
    pub refs: DiffRefs,
    pub old_path: String,
    pub new_path: String,
    /// `text` on a line, or `file` on the whole file.
    pub position_type: &'static str,
    pub old_line: Option<u32>,
    pub new_line: Option<u32>,
    /// For a comment on several lines. The lines above are its last one then.
    pub line_range: Option<LineRange>,
}

#[derive(Clone, Serialize)]
pub struct LineRange {
    pub start: RangeEnd,
    pub end: RangeEnd,
}

#[derive(Clone, Serialize)]
pub struct RangeEnd {
    line_code: String,
    #[serde(rename = "type")]
    kind: Option<&'static str>,
    pub old_line: Option<u32>,
    pub new_line: Option<u32>,
}

/// The name of a line in GitLab, also the anchor in its pages.
pub fn line_code(file: &File, line: &Line) -> String {
    format!("{}_{}_{}", sha(&file.new_path), line.old, line.new)
}

fn find_line(file: &File, old_line: Option<u32>, new_line: Option<u32>) -> Option<usize> {
    file.lines
        .iter()
        .position(|line| line.old_line() == old_line && line.new_line() == new_line)
}

impl RangeEnd {
    fn new(file: &File, line: &Line) -> Self {
        Self {
            line_code: line_code(file, line),
            kind: match line.kind {
                Kind::Added => Some("new"),
                Kind::Removed => Some("old"),
                Kind::Unchanged => None,
            },
            old_line: line.old_line(),
            new_line: line.new_line(),
        }
    }
}

impl Position {
    /// On lines of a file, from the index `first` in its `lines` to `last`.
    pub fn on_lines(version: &Version, file: &File, first: usize, last: usize) -> Self {
        let line = &file.lines[last];
        Self {
            position_type: "text",
            old_line: line.old_line(),
            new_line: line.new_line(),
            line_range: (first != last).then(|| LineRange {
                start: RangeEnd::new(file, &file.lines[first]),
                end: RangeEnd::new(file, line),
            }),
            ..Self::on_file(version, file)
        }
    }

    fn on_file(version: &Version, file: &File) -> Self {
        Self {
            refs: version.refs.clone(),
            old_path: file.old_path.clone(),
            new_path: file.new_path.clone(),
            position_type: "file",
            old_line: None,
            new_line: None,
            line_range: None,
        }
    }

    /// The lines of the file that the comment is on, by their indexes.
    pub fn lines_in(&self, file: &File) -> Vec<usize> {
        if self.new_path != file.new_path || self.position_type == "file" {
            return Vec::new();
        }
        let last = find_line(file, self.old_line, self.new_line);
        let range = self.line_range.as_ref().and_then(|range| {
            let start = find_line(file, range.start.old_line, range.start.new_line)?;
            Some((start..=last?).collect())
        });
        range.unwrap_or_else(|| last.into_iter().collect())
    }

    /// Where the comment is after a push from `from` to `to`, or `None` when its line isn't there
    /// any more.
    pub fn follow(&self, from: &Version, to: &Version) -> Option<Self> {
        let named = |file: &&File| file.new_path == self.new_path;
        let (before, file) = (from.files.iter().find(named)?, to.files.iter().find(named)?);
        if self.position_type == "file" {
            return Some(Self::on_file(to, file));
        }
        let moves = diff::lines(
            before.new.as_deref().unwrap_or_default(),
            file.new.as_deref().unwrap_or_default(),
        );
        let follow = |old_line: Option<u32>, new_line: Option<u32>| match new_line {
            // It only has to be in the new file still, changed or not compared to the old one.
            Some(new_line) => {
                let mut stayed = moves.iter().filter(|line| line.kind == Kind::Unchanged);
                let now = stayed.find(|line| line.old == new_line)?.new;
                let mut lines = file.lines.iter();
                lines.position(|line| line.new_line() == Some(now))
            }
            None => find_line(file, old_line, None),
        };
        let line = follow(self.old_line, self.new_line)?;
        let mut position = Self::on_lines(to, file, line, line);
        if let Some(LineRange { start, end }) = &self.line_range {
            let end_at = |end: &RangeEnd| {
                let line = follow(end.old_line, end.new_line)?;
                Some(RangeEnd::new(file, &file.lines[line]))
            };
            position.line_range = Some(LineRange {
                start: end_at(start)?,
                end: end_at(end)?,
            });
        }
        Some(position)
    }

    /// Reads the `position` of a new comment, as strictly as GitLab: it must be a line of one of
    /// the merge request's versions, and an unchanged line needs both its numbers.
    pub fn read(params: &Params, merge_request: &MergeRequest) -> ApiResult<Self> {
        params.require(&["base_sha", "start_sha", "head_sha", "position_type"])?;
        let sent = |key| Ok(params.text(key)?.unwrap_or_default());
        let refs = DiffRefs {
            base: sent("base_sha")?,
            head: sent("head_sha")?,
            start: sent("start_sha")?,
        };
        let kind = sent("position_type")?;
        if kind != "text" && kind != "file" {
            let name = "position[position_type]";
            return Err(ApiError::invalid(&format!(
                "{name} does not have a valid value"
            )));
        }
        let (old_path, new_path) = (sent("old_path")?, sent("new_path")?);
        let (old_line, new_line) = (params.number("old_line")?, params.number("new_line")?);
        let no_line = old_line.is_none() && new_line.is_none();
        if old_path.is_empty() || new_path.is_empty() || (kind == "text" && no_line) {
            return Err(ApiError::note("position", &["is incomplete"]));
        }

        let mut versions = merge_request.versions.iter();
        let version = versions
            .find(|version| version.refs == refs)
            .ok_or_else(no_such_line)?;
        let mut files = version.files.iter();
        let file = files
            .find(|file| file.old_path == old_path && file.new_path == new_path)
            .ok_or_else(no_such_line)?;
        if kind == "file" {
            return Ok(Self::on_file(version, file));
        }
        let line = find_line(file, old_line, new_line).ok_or_else(no_such_line)?;
        let mut position = Self::on_lines(version, file, line, line);
        if let Some(range) = params.inside("line_range")? {
            position.line_range = Some(read_range(&range, file)?);
        }
        Ok(position)
    }
}

/// What GitLab says about a position that isn't in the diff.
fn no_such_line() -> ApiError {
    ApiError::note(
        "line_code",
        &["can't be blank", "must be a valid line code"],
    )
}

fn read_range(range: &Params, file: &File) -> ApiResult<LineRange> {
    range.require(&["start", "end"])?;
    let end = |key| -> ApiResult<usize> {
        let end = range.inside(key)?.ok_or_else(no_such_range)?;
        let (old_line, new_line) = (end.number("old_line")?, end.number("new_line")?);
        let line = match end.text("line_code")? {
            Some(code) => file
                .lines
                .iter()
                .position(|line| line_code(file, line) == code)
                .filter(|_| old_line.is_none() && new_line.is_none())
                .or_else(|| find_line(file, old_line, new_line))
                .filter(|&at| line_code(file, &file.lines[at]) == code),
            None => find_line(file, old_line, new_line),
        };
        line.ok_or_else(no_such_range)
    };
    let (start, end) = (end("start")?, end("end")?);
    if start > end {
        return Err(no_such_range());
    }
    Ok(LineRange {
        start: RangeEnd::new(file, &file.lines[start]),
        end: RangeEnd::new(file, &file.lines[end]),
    })
}

fn no_such_range() -> ApiError {
    ApiError::note("line_range", &["must start and end at lines of the diff"])
}
