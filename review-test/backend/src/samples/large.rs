//! 300 files with 20,000 changed lines, one of them with 2,500.

use brxsys_review_provider_api::File;

use crate::diff::{changed, hunk};

pub fn files() -> Vec<File> {
    let modules = (1..300).map(|at| {
        let path = format!("modules/area-{:02}/module-{at:03}.ts", at / 20);
        // 17,500 lines in 299 files.
        module(&path, if at <= 158 { 59 } else { 58 })
    });
    modules.chain([module("src/registry.ts", 2500)]).collect()
}

/// A file with this many changed lines, in parts of ten.
fn module(path: &str, lines: u32) -> File {
    let (mut diff, mut left) = (String::new(), lines);
    let (mut old, mut new) = (1, 1);
    while left > 0 {
        let removed = left.min(10) / 2;
        let added = left.min(10) - removed;
        let mut body = String::from(" \n // The same as before.\n export const settings = {\n");
        for at in 0..removed {
            body += &format!(
                "-  field{at}: convert(old.field{at}, {{ line: {} }}),\n",
                old + at
            );
        }
        for at in 0..added {
            body += &format!("+  field{at}: next.field{at} ?? {},\n", new + at);
        }
        body += " }\n \n // The same as after.\n";
        diff += &hunk(old, new, "", &body);
        old += removed + 26;
        new += added + 26;
        left -= removed + added;
    }
    changed(path, diff)
}
