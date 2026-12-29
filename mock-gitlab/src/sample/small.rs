use super::{
    ANNA, BEN, days_ago, files,
    history::{History, Opened, step, texts_before},
    people::{anna, ben},
};
use crate::{
    model::{DEVELOPER, MergeRequest, Project},
    repository::{Person, Signature},
};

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
        path: "example/platform/api",
        public: false,
        members: vec![(BEN, DEVELOPER)],
        description: "What the shop talks to",
        created_at: days_ago(200),
        repository: history.repository,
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
        path: "example/handbook",
        public: true,
        members: vec![(ANNA, DEVELOPER)],
        description: "How we write",
        created_at: days_ago(250),
        repository: history.repository,
    };
    (project, vec![escaped, tone])
}
