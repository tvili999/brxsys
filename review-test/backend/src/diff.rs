//! Writing the samples' files: diffs whose line numbers and counts are right.

use brxsys_review_provider_api::{Change, File};

/// A part of a diff. `body` has its lines, each starting with ` `, `+`, `-` or `\`.
pub fn hunk(old_start: u32, new_start: u32, section: &str, body: &str) -> String {
    let count = |sign| count(body, sign);
    let (same, removed, added) = (count(' '), count('-'), count('+'));
    let section = if section.is_empty() {
        String::new()
    } else {
        format!(" {section}")
    };
    format!(
        "@@ -{old_start},{} +{new_start},{} @@{section}\n{body}",
        same + removed,
        same + added
    )
}

fn count(diff: &str, sign: char) -> u32 {
    diff.lines().filter(|line| line.starts_with(sign)).count() as u32
}

pub fn changed(path: &str, diff: String) -> File {
    File {
        old_path: path.into(),
        new_path: path.into(),
        change: Change::Changed,
        added: Some(count(&diff, '+')),
        removed: Some(count(&diff, '-')),
        diff: Some(diff),
        no_diff: None,
        generated: false,
    }
}
