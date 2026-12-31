//! The sample merge requests. All of them are made up, and so is where they are.

mod automation;
mod commits;
mod every_kind;
mod large;

use std::time::{SystemTime, UNIX_EPOCH};

use brxsys_review_provider_api::{Commit, Commits, File, Files, Review, State};

use commits::SampleCommit;

pub const HOST: &str = "git.example.com";
pub const ADDRESS: &str = "https://git.example.com/";
const PROJECT: &str = "https://git.example.com/example/board/-/merge_requests/";

pub struct Sample {
    pub number: u32,
    /// What it's there to show, for the package's own page.
    pub about: &'static str,
    title: &'static str,
    state: State,
    source_branch: &'static str,
    pub behaviour: Behaviour,
    changes: fn() -> Vec<File>,
    commits: fn() -> Vec<SampleCommit>,
    /// Whether it gets a new version every minute.
    moving: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Behaviour {
    Normal,
    /// Answers after some seconds.
    Slow,
    NeedsAccount,
    /// Its host can't be reached.
    Down,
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

    pub fn commits(&self) -> Commits {
        let commits = self.named_commits().into_iter().enumerate();
        Commits {
            version: self.version(),
            commits: commits
                .map(|(position, (id, commit))| commit.describe(id, position))
                .collect(),
        }
    }

    pub fn commit(&self, id: &str) -> Option<Commit> {
        self.commits().commits.into_iter().find(|it| it.id == id)
    }

    pub fn commit_files(&self, id: &str) -> Option<Files> {
        let mut commits = self.named_commits().into_iter();
        let (id, commit) = commits.find(|(it, _)| it == id)?;
        Some(Files {
            version: id,
            files: commit.files,
            incomplete: false,
        })
    }

    fn named_commits(&self) -> Vec<(String, SampleCommit)> {
        let commits = (self.commits)();
        let last = commits.len().saturating_sub(1);
        let name = |(position, commit)| {
            let amended_in = (position == last).then(|| self.version());
            let id = commits::id_of((self.number, position, amended_in));
            (id, commit)
        };
        commits.into_iter().enumerate().map(name).collect()
    }

    fn version(&self) -> String {
        if !self.moving {
            return "1".into();
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        (now.unwrap_or_default().as_secs() / 60).to_string()
    }
}

/// The merge request's number in an address, which can go on after it.
pub fn number_in(url: &str) -> Option<u32> {
    let rest = url.strip_prefix(PROJECT)?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    rest[..end].parse().ok()
}

pub fn all() -> Vec<Sample> {
    let sample = |number, about, title, changes, commits| Sample {
        number,
        about,
        title,
        state: State::Open,
        source_branch: "34-run-on-card",
        behaviour: Behaviour::Normal,
        changes,
        commits,
        moving: false,
    };
    const AUTOMATION: &str = "Run a stage’s automation when a card enters it";
    vec![
        sample(
            41,
            "A usual one",
            AUTOMATION,
            automation::files,
            commits::of_automation,
        ),
        Sample {
            state: State::Draft,
            source_branch: "feature/<i>every-kind</i>-of-file-and-a-long-branch-name-to-go-with-it",
            ..sample(
                42,
                "Every kind of file, and texts that are easy to show wrong",
                "Escape <script>alert(\"&amp;\")</script> & <b>friends</b>",
                every_kind::files,
                commits::of_every_kind,
            )
        },
        Sample {
            state: State::Merged,
            ..sample(
                43,
                "300 files with 20,000 changed lines",
                "Move every module to the new format",
                large::files,
                commits::of_large,
            )
        },
        Sample {
            behaviour: Behaviour::NeedsAccount,
            ..sample(
                44,
                "Needs a connected account",
                AUTOMATION,
                automation::files,
                commits::of_automation,
            )
        },
        Sample {
            state: State::Closed,
            ..sample(
                45,
                "Without changes",
                "Prepare the next one",
                Vec::new,
                commits::none,
            )
        },
        Sample {
            behaviour: Behaviour::Slow,
            ..sample(
                46,
                "Answers slowly",
                AUTOMATION,
                automation::files,
                commits::of_automation,
            )
        },
        Sample {
            behaviour: Behaviour::Down,
            ..sample(
                47,
                "Its host can't be reached",
                AUTOMATION,
                Vec::new,
                commits::none,
            )
        },
        Sample {
            moving: true,
            ..sample(
                48,
                "Gets a new version every minute, whose last commit is another one",
                AUTOMATION,
                automation::files,
                commits::of_automation,
            )
        },
        sample(
            49,
            "120 commits",
            "Write a note every hour",
            commits::files_of_many,
            commits::many,
        ),
    ]
}
