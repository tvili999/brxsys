use chrono::Duration;

use super::{
    ANNA, BEN, days_ago,
    history::{History, Opened, step},
    people::{anna, ben},
};
use crate::{
    diff::File,
    merging::{MergeSettings, Method, SquashOption},
    model::{DEVELOPER, MAINTAINER, MergeRequest, Project, Time},
    repository::Signature,
};

const INVOICES: u64 = 108;

fn hours_ago(hours: i64) -> Time {
    days_ago(0) - Duration::hours(hours)
}

fn started(id: u64, title: &str) -> History {
    let mut history = History::new(id);
    let texts = vec![
        ("README.md".to_owned(), format!("# {title}\n")),
        ("config/limits.toml".to_owned(), "minutes = 5\n".to_owned()),
    ];
    let by_anna = Signature::by(anna(), days_ago(40));
    history.commit("Initial commit", by_anna, texts);
    history
}

struct Change {
    id: u64,
    iid: u64,
    title: &'static str,
    file: File,
    hours_ago: i64,
}

fn open(history: &mut History, project: u64, change: Change) -> MergeRequest {
    let Change { id, iid, file, .. } = change;
    let (author, person) = if iid.is_multiple_of(2) {
        (BEN, ben())
    } else {
        (ANNA, anna())
    };
    let title = change.title.trim_start_matches("Draft: ");
    let notes = File::new(
        &format!("docs/changes/{iid}.md"),
        None,
        Some(&format!("# {title}\n")),
    );
    let started_at = hours_ago(change.hours_ago);
    let pushed_at = started_at + Duration::minutes(30);
    let tested_at = started_at + Duration::minutes(40);
    let steps = vec![
        step(started_at, person.clone(), title, vec![file.clone()]),
        step(
            pushed_at,
            person,
            "Write down what changes",
            vec![file, notes],
        ),
    ];
    let opened = Opened {
        id,
        iid,
        author,
        title: change.title.to_owned(),
        source_branch: format!("change-{iid}"),
        steps_of_versions: vec![steps],
    };
    let mut merge_request = history.open(project, opened);
    merge_request.created_at = pushed_at;
    merge_request.updated_at = tested_at;
    merge_request.draft = change.title != title;
    merge_request
}

fn new_file(name: &str) -> File {
    let path = format!("src/{name}.ts");
    File::new(&path, None, Some(&format!("export const {name} = true\n")))
}

pub fn invoices() -> (Project, Vec<MergeRequest>) {
    let mut history = started(INVOICES, "Invoices");
    let merge_requests = [
        (1, "Number the invoices", "numbers"),
        (2, "Send the invoices", "sending"),
    ]
    .map(|(iid, title, name)| {
        let change = Change {
            id: 30 + iid,
            iid,
            title,
            file: new_file(name),
            hours_ago: 10 - iid as i64,
        };
        open(&mut history, INVOICES, change)
    });
    let project = Project {
        id: INVOICES,
        path: "example/platform/invoices",
        public: false,
        members: vec![(ANNA, DEVELOPER), (BEN, MAINTAINER)],
        description: "Is only ever fast-forwarded",
        created_at: days_ago(230),
        repository: history.repository,
        merging: MergeSettings {
            method: Method::Ff,
            squash_option: SquashOption::DefaultOn,
            remove_source_branch_after_merge: false,
            developers_can_merge: false,
            ..MergeSettings::default()
        },
    };
    (project, merge_requests.into())
}
