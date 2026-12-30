use chrono::Duration;

use super::{
    ANNA, BEN, days_ago,
    history::{History, Opened, step},
    people::{anna, ben, dependency_bot},
};
use crate::{
    diff::File,
    discussions::{Discussion, Kind},
    merging::{MergeSettings, Method, SquashOption},
    model::{DEVELOPER, Gitlab, MAINTAINER, MergeRequest, Project, Time},
    pipelines::{Pipeline, Status},
    repository::Signature,
};

const PAYMENTS: u64 = 107;
const INVOICES: u64 = 108;
const WITH_AN_OPEN_DISCUSSION: u64 = 7;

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
    pipeline: Status,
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
    merge_request.versions[0].pipeline = Some(Pipeline {
        status: change.pipeline,
        since: tested_at,
    });
    merge_request
}

fn new_file(name: &str) -> File {
    let path = format!("src/{name}.ts");
    File::new(&path, None, Some(&format!("export const {name} = true\n")))
}

pub fn payments() -> (Project, Vec<MergeRequest>) {
    let mut history = started(PAYMENTS, "Payments");
    let change = |iid, title, file, pipeline, hours_ago| Change {
        id: 20 + iid,
        iid,
        title,
        file,
        pipeline,
        hours_ago,
    };
    let old_limits = Some("minutes = 5\n");
    let longer = File::new("config/limits.toml", old_limits, Some("minutes = 10\n"));
    let behind = [
        change(
            2,
            "Pay by bank transfer",
            new_file("transfer"),
            Status::Success,
            22,
        ),
        change(5, "Wait longer for a payment", longer, Status::Success, 21),
    ];
    let mut merge_requests: Vec<MergeRequest> = behind
        .map(|change| open(&mut history, PAYMENTS, change))
        .into();
    history.commit(
        "Wait less for a payment",
        Signature::by(anna(), hours_ago(19)),
        vec![("config/limits.toml".into(), "minutes = 3\n".into())],
    );
    history.commit(
        "Update the driver of the terminal",
        Signature::by(dependency_bot(), hours_ago(18)),
        vec![("config/driver.toml".into(), "version = 2\n".into())],
    );
    let up_to_date = [
        (1, "Pay by card", "card", Status::Success),
        (3, "Pay with a voucher", "voucher", Status::Running),
        (4, "Pay in two parts", "split", Status::Failed),
        (6, "Draft: Pay with points", "points", Status::Success),
        (
            WITH_AN_OPEN_DISCUSSION,
            "Pay later",
            "later",
            Status::Success,
        ),
    ];
    merge_requests.extend(up_to_date.map(|(iid, title, name, pipeline)| {
        let hours_ago = 17 - iid as i64;
        let change = change(iid, title, new_file(name), pipeline, hours_ago);
        open(&mut history, PAYMENTS, change)
    }));
    merge_requests.sort_by_key(|it| it.iid);
    let project = Project {
        id: PAYMENTS,
        path: "example/platform/payments".to_owned(),
        former_paths: vec![],
        public: false,
        members: vec![(ANNA, MAINTAINER), (BEN, DEVELOPER)],
        description: "Has a merge request for each reason not to merge",
        created_at: days_ago(240),
        repository: history.repository,
        merging: MergeSettings {
            method: Method::RebaseMerge,
            only_allow_merge_if_pipeline_succeeds: true,
            only_allow_merge_if_all_discussions_are_resolved: true,
            developers_can_merge: false,
            ..MergeSettings::default()
        },
    };
    (project, merge_requests)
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
            pipeline: Status::Success,
            hours_ago: 10 - iid as i64,
        };
        open(&mut history, INVOICES, change)
    });
    let project = Project {
        id: INVOICES,
        path: "example/platform/invoices".to_owned(),
        former_paths: vec![],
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

pub fn discuss(gitlab: &mut Gitlab) {
    let mut merge_requests = gitlab.merge_requests.iter();
    let at = merge_requests
        .position(|it| it.project == PAYMENTS && it.iid == WITH_AN_OPEN_DISCUSSION)
        .expect("it's in the sample");
    let text = "Who pays when the customer never does?";
    let note = gitlab.new_note(Kind::Thread, BEN, text, hours_ago(5));
    let discussions = &mut gitlab.merge_requests[at].discussions;
    discussions.push(Discussion::new(note));
}
