use super::{
    ANNA, BEN, CARA, days_ago, files,
    history::{History, Opened, step, texts_before},
    people::{anna, ben},
};
use crate::{
    diff::File,
    merging::{MergeSettings, SquashOption},
    model::{DEVELOPER, MAINTAINER, MergeRequest, Project},
    repository::{Person, Signature},
};

const LIBRARIES: [&str; 24] = [
    "example/libraries/addresses",
    "example/libraries/audio",
    "example/libraries/barcodes",
    "example/libraries/cache",
    "example/libraries/calendar",
    "example/libraries/charts",
    "example/libraries/colors",
    "example/libraries/currencies",
    "example/libraries/dates",
    "example/libraries/email",
    "example/libraries/events",
    "example/libraries/files",
    "example/libraries/forms",
    "example/libraries/icons",
    "example/libraries/images",
    "example/libraries/labels",
    "example/libraries/logging",
    "example/libraries/maps",
    "example/libraries/numbers",
    "example/libraries/printing",
    "example/libraries/queues",
    "example/libraries/routing",
    "example/libraries/units",
    "example/libraries/weather",
];
const FIRST_LIBRARY: u64 = 201;

fn started(id: u64, by: Person, texts: Vec<(String, String)>) -> History {
    let mut history = History::new(id);
    let readme = ("README.md".to_owned(), format!("# Project {id}\n"));
    history.commit(
        "Initial commit",
        Signature::by(by.clone(), days_ago(60)),
        vec![readme],
    );
    history.commit(
        "Add the first files",
        Signature::by(by, days_ago(50)),
        texts,
    );
    history
}

fn opened(id: u64, iid: u64, author: u64, title: &str) -> Opened {
    Opened {
        id,
        iid,
        author,
        title: title.to_owned(),
        source_branch: format!("feature-{iid}"),
        steps_of_versions: vec![],
    }
}

pub fn api() -> (Project, Vec<MergeRequest>) {
    let files = files::uploads();
    let mut history = started(102, ben(), texts_before(&files));
    let limit = step(days_ago(4), ben(), "Limit the size of uploads", files);
    let limit = Opened {
        steps_of_versions: vec![vec![limit]],
        ..opened(5, 1, BEN, "Draft: Limit the size of uploads")
    };
    let limit = MergeRequest {
        draft: true,
        ..history.open(102, limit)
    };
    let project = Project {
        id: 102,
        path: "example/platform/api".to_owned(),
        former_paths: vec![],
        public: false,
        members: vec![(BEN, DEVELOPER)],
        description: "What the shop talks to",
        created_at: days_ago(200),
        repository: history.repository,
        merging: MergeSettings::default(),
    };
    (project, vec![limit])
}

pub fn handbook() -> (Project, Vec<MergeRequest>) {
    let files = files::handbook();
    let mut history = started(103, anna(), texts_before(&files));
    let mut open = |id, iid, title: &str| {
        let steps = vec![
            step(days_ago(5), anna(), title, files[..1].to_vec()),
            step(days_ago(4), anna(), "Add an empty guide", files.clone()),
        ];
        let opened = Opened {
            steps_of_versions: vec![steps],
            ..opened(id, iid, ANNA, title)
        };
        history.open(103, opened)
    };
    let escaped = open(6, 1, "Describe <code> & \"quotes\"");
    let tone = MergeRequest {
        locked: true,
        ..open(7, 2, "Agree on the tone of the handbook")
    };
    let project = Project {
        id: 103,
        path: "example/handbook".to_owned(),
        former_paths: vec![],
        public: true,
        members: vec![(ANNA, DEVELOPER)],
        description: "How we write",
        created_at: days_ago(250),
        repository: history.repository,
        merging: MergeSettings {
            squash_option: SquashOption::Always,
            ..MergeSettings::default()
        },
    };
    (project, vec![escaped, tone])
}

pub fn empty() -> Project {
    Project {
        id: 105,
        path: "example/platform/empty".to_owned(),
        former_paths: vec![],
        public: false,
        members: vec![(ANNA, MAINTAINER), (BEN, DEVELOPER)],
        description: "Nothing was pushed to it yet",
        created_at: days_ago(20),
        repository: History::new(105).repository,
        merging: MergeSettings::default(),
    }
}

pub fn notes_of_cara() -> Project {
    let texts = vec![("notes.md".to_owned(), "Buy milk.\n".to_owned())];
    Project {
        id: 106,
        path: "example/notes".to_owned(),
        former_paths: vec![],
        public: false,
        members: vec![(CARA, MAINTAINER)],
        description: "Only cara sees it",
        created_at: days_ago(70),
        repository: started(106, ben(), texts).repository,
        merging: MergeSettings::default(),
    }
}

pub fn libraries() -> Vec<Project> {
    let libraries = (FIRST_LIBRARY..).zip(LIBRARIES);
    libraries
        .map(|(id, path)| {
            let age = id - FIRST_LIBRARY;
            let file = File::new("src/lib.rs", None, Some("pub fn run() {}\n"));
            let new = file.new.unwrap_or_default();
            let mut history = started(id, anna(), vec![(file.new_path, new)]);
            history.tag("v1.0.0", "", None);
            Project {
                id,
                path: path.to_owned(),
                former_paths: vec![],
                public: false,
                members: vec![(ANNA, MAINTAINER), (BEN, DEVELOPER)],
                description: "Used by several projects",
                created_at: days_ago(190 - age as i64),
                repository: history.repository,
                merging: MergeSettings::default(),
            }
        })
        .collect()
}
