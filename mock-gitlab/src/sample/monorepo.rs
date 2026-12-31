use std::collections::VecDeque;

use chrono::Duration;

use super::{
    ANNA, BEN, days_ago,
    history::{History, Opened, step},
    people::{anna, ben, dependency_bot, dora_without_an_account},
};
use crate::{
    diff::File,
    discussions::{Discussion, Kind},
    merging::{MergeSettings, SquashOption},
    model::{DEVELOPER, Gitlab, MergeRequest, Project, Time},
    repository::{Person, Signature},
};

const ID: u64 = 104;
const PATH: &str = "example/platform/monorepo";
const MERGE_REQUESTS: u64 = 345;
const MERGED_AFTER: u64 = 3;
const FIRST_MERGE_REQUEST_ID: u64 = 1001;

const CHANGES: [&str; 6] = [
    "Show",
    "Speed up",
    "Simplify",
    "Translate",
    "Test",
    "Document",
];
const AREAS: [&str; 11] = [
    "billing", "search", "orders", "stock", "returns", "reports", "accounts", "mail", "prices",
    "payments", "invoices",
];
const PARTS: [&str; 5] = ["list", "form", "import", "export", "history"];

fn at(number: u64, hours: i64) -> Time {
    days_ago((MERGE_REQUESTS - number) as i64 + 1) + Duration::hours(hours)
}

fn title(number: u64) -> String {
    let number = number as usize;
    let change = CHANGES[number % CHANGES.len()];
    let area = AREAS[number % AREAS.len()];
    let part = PARTS[number % PARTS.len()];
    format!("{change} the {area} {part}")
}

fn author(number: u64) -> (u64, Person) {
    match number % 5 {
        0 | 3 => (BEN, ben()),
        _ => (ANNA, anna()),
    }
}

fn is_merged(iid: u64) -> bool {
    !iid.is_multiple_of(3) && iid + MERGED_AFTER <= MERGE_REQUESTS
}

pub fn monorepo() -> (Project, Vec<MergeRequest>) {
    let mut history = History::new(ID);
    let readme = ("README.md".to_owned(), "# Everything\n".to_owned());
    history.commit(
        "Initial commit",
        Signature::by(anna(), at(0, 0)),
        vec![readme],
    );
    let mut merge_requests = Vec::new();
    let mut waiting = VecDeque::new();
    for iid in 1..=MERGE_REQUESTS {
        let area = AREAS[iid as usize % AREAS.len()];
        let version = format!("version = {iid}\n");
        history.commit(
            &format!("Update what {area} needs"),
            Signature::by(dependency_bot(), at(iid, 1)),
            vec![(format!("services/{area}/versions.toml"), version)],
        );
        waiting.push_back(open(&mut history, iid));
        if waiting.len() as u64 > MERGED_AFTER {
            let earliest = waiting.pop_front();
            merge_requests.extend(earliest.map(|it| close(&mut history, it, at(iid, 8))));
        }
        if iid.is_multiple_of(30) {
            let release = format!("v{}.0.0", iid / 30);
            history.tag(&release, &format!("Release {release}"), Some(at(iid, 9)));
        }
    }
    merge_requests.extend(waiting);
    let project = Project {
        id: ID,
        path: PATH.to_owned(),
        former_paths: vec![],
        public: false,
        members: vec![(ANNA, DEVELOPER), (BEN, DEVELOPER)],
        description: "Over 1,000 commits and 100 branches",
        created_at: days_ago(390),
        repository: history.repository,
        merging: MergeSettings {
            squash_option: SquashOption::Never,
            ..MergeSettings::default()
        },
    };
    (project, merge_requests)
}

fn open(history: &mut History, iid: u64) -> MergeRequest {
    let (author, person) = author(iid);
    let title = title(iid);
    let slug = title.to_lowercase().replace(' ', "-");
    let path = format!("docs/changes/{iid:03}.md");
    let first = File::new(&path, None, Some(&format!("# {title}\n")));
    let second = File::new(&path, None, Some(&format!("# {title}\n\nIt's done.\n")));
    let helper = if iid.is_multiple_of(4) {
        dora_without_an_account()
    } else {
        person.clone()
    };
    let steps = vec![
        step(
            at(iid, 3),
            person,
            &format!("Start to {}", title.to_lowercase()),
            vec![first],
        ),
        step(at(iid, 5), helper, &title, vec![second]),
    ];
    let opened = Opened {
        id: FIRST_MERGE_REQUEST_ID + iid - 1,
        iid,
        author,
        title,
        source_branch: format!("change/{iid}-{slug}"),
        steps_of_versions: vec![steps],
    };
    MergeRequest {
        created_at: at(iid, 4),
        updated_at: at(iid, 5),
        ..history.open(ID, opened)
    }
}

fn close(history: &mut History, mut merge_request: MergeRequest, at: Time) -> MergeRequest {
    if is_merged(merge_request.iid) {
        history.accept(&mut merge_request, PATH, (BEN, ben()), at);
    } else if merge_request.iid.is_multiple_of(2) {
        merge_request.state = "closed";
        merge_request.updated_at = at;
    }
    merge_request
}

pub fn discuss(gitlab: &mut Gitlab) {
    for index in 0..gitlab.merge_requests.len() {
        let merge_request = &gitlab.merge_requests[index];
        if merge_request.project != ID || !merge_request.iid.is_multiple_of(5) {
            continue;
        }
        let at = merge_request.updated_at;
        let note = gitlab.new_note(Kind::Comment, ANNA, "Looks good.", at);
        let discussions = &mut gitlab.merge_requests[index].discussions;
        discussions.push(Discussion::new(note));
    }
}
