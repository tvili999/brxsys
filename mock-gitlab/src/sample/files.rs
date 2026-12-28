//! The files of the sample merge requests.

use crate::diff::File;

/// Applies changes that must all be possible.
fn change(text: &str, changes: &[(&str, &str)]) -> String {
    changes.iter().fold(text.to_owned(), |text, (from, to)| {
        assert!(text.contains(from), "{from} isn't in the sample");
        text.replacen(from, to, 1)
    })
}

fn changed(path: &str, old: &str, changes: &[(&str, &str)]) -> File {
    File::new(path, Some(old), Some(&change(old, changes)))
}

pub fn banner() -> Vec<File> {
    vec![File::new(
        "src/Banner.tsx",
        Some("export const Banner = () => <p>Sale!</p>\n"),
        None,
    )]
}

pub fn uploads() -> Vec<File> {
    vec![changed(
        "src/uploads.rs",
        "pub const MAX_SIZE: usize = usize::MAX;\n",
        &[("usize::MAX", "10 * 1024 * 1024")],
    )]
}
