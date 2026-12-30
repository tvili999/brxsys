use brxsys_review_provider_api::{File, ProjectCommit, Ref, Refs};

use super::{
    ADDRESS,
    commits::{ANNA, BEN, MARKDOWN, SampleCommit, WRAPPED_WITH_TRAILERS, commit, id_of},
};
use crate::{diff::added, projects::BOARD};

type Row = (
    &'static str,
    &'static [&'static str],
    &'static str,
    &'static str,
);

const NEWEST_FIRST: [Row; 21] = [
    (
        "trial",
        &["main-6", "card-3"],
        BEN,
        "Trial merge, which is on no branch",
    ),
    ("ui-2", &["ui-1"], BEN, "Show the run on the card"),
    (
        "ui-1",
        &["card-2"],
        BEN,
        "Start the page from the unfinished branch",
    ),
    ("card-3", &["card-2"], ANNA, MARKDOWN),
    ("card-2", &["card-1"], ANNA, WRAPPED_WITH_TRAILERS),
    (
        "main-6",
        &["main-5", "long-3"],
        ANNA,
        "Merge branch 'long' into 'main'",
    ),
    (
        "long-3",
        &["long-2", "main-5"],
        BEN,
        "Merge branch 'main' into 'long'",
    ),
    (
        "card-1",
        &["main-5"],
        ANNA,
        "Keep what a card's stage started",
    ),
    (
        "main-5",
        &["main-4", "fix-1"],
        ANNA,
        "Merge branch 'fix' into 'main'",
    ),
    (
        "fix-1",
        &["main-4"],
        BEN,
        "Escape <b>names</b> & \"quotes\" in the list",
    ),
    (
        "long-2",
        &["long-1", "main-4"],
        BEN,
        "Merge branch 'main' into 'long'",
    ),
    (
        "main-4",
        &["main-3", "left", "right"],
        ANNA,
        "Merge branches 'left' and 'right'",
    ),
    ("right", &["main-3"], BEN, "Move the right side"),
    ("left", &["main-3"], ANNA, "Move the left side"),
    ("long-1", &["main-3"], BEN, "Begin what takes long"),
    ("old", &["main-2"], ANNA, "Try something that was given up"),
    ("main-3", &["main-2"], ANNA, ""),
    (
        "main-2",
        &["main-1"],
        BEN,
        "Name the project & its <i>parts</i>",
    ),
    ("site-2", &["site-1"], ANNA, "Write the first page"),
    (
        "site-1",
        &[],
        ANNA,
        "Begin the website, with a history of its own",
    ),
    ("main-1", &["many-1"], ANNA, "Go on after the notes"),
];

const NOTES: usize = 60;

const BRANCHES: [(&str, &str); 6] = [
    ("34-run-on-card", "card-3"),
    (
        "feature/a-page-that-starts-from-an-unfinished-branch",
        "ui-2",
    ),
    ("long", "long-3"),
    ("main", "main-6"),
    ("old", "old"),
    ("website", "site-2"),
];

const TAGS: [(&str, &str); 3] = [
    ("v2.0.0", "main-5"),
    ("v2.0.0-rc.1", "main-5"),
    ("v1.0.0", "main-2"),
];

const NO_REFS: Refs = Refs {
    default_branch: None,
    branches: vec![],
    tags: vec![],
};

fn id_named(name: &str) -> String {
    id_of(("history", name))
}

pub fn refs(project: &str) -> Refs {
    if project != format!("{ADDRESS}{BOARD}") {
        return NO_REFS;
    }
    let named = |(name, at): (&str, &str)| Ref {
        name: name.into(),
        commit: id_named(at),
    };
    Refs {
        default_branch: Some("main".into()),
        branches: BRANCHES.into_iter().map(named).collect(),
        tags: TAGS.into_iter().map(named).collect(),
    }
}

struct Made {
    id: String,
    parents: Vec<String>,
    sample: SampleCommit,
}

fn made(name: &str, parents: &[&str], author: &'static str, message: &str) -> Made {
    let file = added(&format!("docs/{name}.md"), &format!("{message}\n"));
    Made {
        id: id_named(name),
        parents: parents.iter().map(|parent| id_named(parent)).collect(),
        sample: commit(author, message, vec![file]),
    }
}

fn all() -> Vec<Made> {
    let drawn = NEWEST_FIRST
        .iter()
        .map(|(name, parents, author, message)| made(name, parents, author, message));
    let notes = (1..=NOTES).map(|number| {
        let earlier = format!("many-{}", number + 1);
        let parents: &[&str] = if number < NOTES { &[&earlier] } else { &[] };
        let message = format!("Write note {}", NOTES + 1 - number);
        made(&format!("many-{number}"), parents, ANNA, &message)
    });
    drawn.chain(notes).collect()
}

pub fn commits(project: &str) -> Vec<ProjectCommit> {
    if project != format!("{ADDRESS}{BOARD}") {
        return vec![];
    }
    let all = all();
    let count = all.len();
    let described = all.into_iter().enumerate().map(|(at, made)| {
        let url = format!("{project}/-/commit/{}", made.id);
        ProjectCommit {
            commit: made.sample.describe(made.id, count - 1 - at),
            parents: made.parents,
            url,
        }
    });
    described.collect()
}

pub fn files(project: &str, id: &str) -> Option<Vec<File>> {
    if project != format!("{ADDRESS}{BOARD}") {
        return None;
    }
    let found = all().into_iter().find(|made| made.id == id)?;
    Some(found.sample.files)
}
