use super::{
    ANNA, BEN, SHOP, days_ago, files,
    history::{History, Opened, Step, step, texts_before},
    people::{anna, ben},
};
use crate::{
    model::{DEVELOPER, MAINTAINER, MergeRequest, Project},
    repository::Signature,
};

const ID: u64 = 101;

pub fn shop() -> (Project, Vec<MergeRequest>) {
    let mut history = History::new(ID);
    before_the_merge_requests(&mut history);
    let merge_requests = open_merge_requests(&mut history);
    let project = Project {
        id: ID,
        path: SHOP,
        public: false,
        members: vec![(ANNA, MAINTAINER), (BEN, DEVELOPER)],
        description: "The web shop",
        created_at: days_ago(300),
        repository: history.repository,
    };
    (project, merge_requests)
}

fn readme(text: &str) -> Vec<(String, String)> {
    vec![("README.md".into(), format!("# Shop\n\n{text}\n"))]
}

fn before_the_merge_requests(history: &mut History) {
    let anna_at = |days| Signature::by(anna(), days_ago(days));
    let ben_at = |days| Signature::by(ben(), days_ago(days));
    history.commit("Initial commit", anna_at(40), readme("Sells things."));
    let basket = texts_before(&files::basket(2));
    history.commit("Add the basket", anna_at(38), basket);
    let catalog = texts_before(&files::catalog());
    history.commit("Add the catalog", ben_at(35), catalog);
    let banner = texts_before(&files::banner());
    history.commit("Add a banner for the sale", anna_at(30), banner);
}

fn open_merge_requests(history: &mut History) -> Vec<MergeRequest> {
    let mut open = |id, iid, author, title: &str, steps_of_versions| {
        let opened = Opened {
            id,
            iid,
            author,
            title: title.to_owned(),
            source_branch: format!("feature-{iid}"),
            steps_of_versions,
        };
        history.open(ID, opened)
    };
    let basket = open(1, 1, ANNA, "Show the delivery date in the basket", basket());
    let checkout = open(2, 2, BEN, "Prepare the new checkout", vec![vec![]]);
    let catalog = open(3, 3, BEN, "Move the catalog to the new format", catalog());
    let without_banner = vec![vec![step(
        days_ago(4),
        anna(),
        "Remove the old banner",
        files::banner(),
    )]];
    let banner = open(4, 4, ANNA, "Remove the old banner", without_banner);
    vec![
        MergeRequest {
            description: "The basket says when the order arrives.\n\n- [x] Weekends are skipped",
            ..basket
        },
        checkout,
        catalog,
        MergeRequest {
            state: "merged",
            ..banner
        },
    ]
}

fn basket() -> Vec<Vec<Step>> {
    let title = "Show the delivery date in the basket";
    let first = step(days_ago(4), anna(), title, files::basket(1));
    let second = step(
        days_ago(3),
        anna(),
        "Give the workdays a name",
        files::basket(2),
    );
    vec![vec![first], vec![second]]
}

fn catalog() -> Vec<Vec<Step>> {
    let title = "Rename the fields of the catalog";
    vec![vec![step(days_ago(4), ben(), title, files::catalog())]]
}
