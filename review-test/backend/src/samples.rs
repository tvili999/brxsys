//! The sample merge requests. All of them are made up, and so is where they are.

mod automation;

use brxsys_review_provider_api::{File, Files, Review, State};

pub const HOST: &str = "git.example.com";
pub const ADDRESS: &str = "https://git.example.com/";
const PROJECT: &str = "https://git.example.com/example/board/-/merge_requests/";

pub struct Sample {
    pub number: u32,
    title: &'static str,
    state: State,
    source_branch: &'static str,
    changes: fn() -> Vec<File>,
}

impl Sample {
    pub fn address(&self) -> String {
        format!("{PROJECT}{}", self.number)
    }

    pub fn review(&self) -> Review {
        Review {
            title: self.title.into(),
            number: format!("!{}", self.number),
            state: self.state,
            author: "Anna Example".into(),
            source_branch: self.source_branch.into(),
            target_branch: "main".into(),
            url: self.address(),
            version: self.version(),
        }
    }

    pub fn files(&self) -> Files {
        Files {
            version: self.version(),
            files: (self.changes)(),
            incomplete: false,
        }
    }

    fn version(&self) -> String {
        "1".into()
    }
}

/// The merge request's number in an address, which can go on after it.
pub fn number_in(url: &str) -> Option<u32> {
    let rest = url.strip_prefix(PROJECT)?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    rest[..end].parse().ok()
}

pub fn all() -> Vec<Sample> {
    vec![Sample {
        number: 41,
        title: "Run a stage’s automation when a card enters it",
        state: State::Open,
        source_branch: "34-run-on-card",
        changes: automation::files,
    }]
}
