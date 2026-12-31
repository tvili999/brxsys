use chrono::Duration;

use super::{
    ANNA, BEN, SHOP, days_ago, files,
    history::{History, Opened, Step, step, texts_before},
    messages,
    people::{anna, ben, dependency_bot, dora_without_an_account},
};
use crate::{
    diff::File,
    merging::MergeSettings,
    model::{DEVELOPER, MAINTAINER, MergeRequest, Project},
    repository::{DEFAULT_BRANCH, Signature},
};

const ID: u64 = 101;

pub fn shop() -> (Project, Vec<MergeRequest>) {
    let mut history = History::new(ID);
    before_the_merge_requests(&mut history);
    let merge_requests = open_merge_requests(&mut history);
    after_the_merge_requests(&mut history);
    let project = Project {
        id: ID,
        path: SHOP.to_owned(),
        former_paths: vec![],
        public: false,
        members: vec![(ANNA, MAINTAINER), (BEN, DEVELOPER)],
        description: "The web shop",
        created_at: days_ago(300),
        repository: history.repository,
        merging: MergeSettings::default(),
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
    history.tag("v0.1.0", "", None);

    history.start("search", DEFAULT_BRANCH);
    let search = |lines| File::new("src/search.ts", None, Some(lines));
    let first = step(
        days_ago(36),
        ben(),
        "Search by name",
        vec![search("name\n")],
    );
    history.commit_step("search", first);
    let catalog = texts_before(&files::catalog());
    history.commit("Add the catalog", ben_at(35), catalog);
    let second = vec![search("name\nprice\n")];
    history.commit_step(
        "search",
        step(days_ago(34), anna(), "Search by price", second),
    );
    history.merge("search", "Merge branch 'search' into 'main'", anna_at(33));
    history.repository.branches.remove("search");

    let rebased = Signature {
        author: dora_without_an_account(),
        authored_at: days_ago(45),
        committer: ben(),
        committed_at: days_ago(30),
    };
    let banner = texts_before(&files::banner());
    history.commit("Add a banner for the sale", rebased, banner);
    history.tag(
        "v1.0.0",
        "The first release\n\nWith a sale.",
        Some(days_ago(29)),
    );

    history.start("clock-that-is-behind", DEFAULT_BRANCH);
    let notes = File::new("docs/clocks.md", None, Some("This clock is behind.\n"));
    let older_than_its_parent = step(days_ago(37), ben(), "Write about clocks", vec![notes]);
    history.commit_step("clock-that-is-behind", older_than_its_parent);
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
    let mut banner = open(4, 4, ANNA, "Remove the old banner", without_banner);
    let guide = open(8, 5, ANNA, "Write about the shop", guide());
    let discount = File::new("src/discount.ts", None, Some("export const discount = 5\n"));
    let discount = step(days_ago(6), ben(), "Add a discount", vec![discount]);
    let discount = open(9, 6, BEN, "Give everyone a discount", vec![vec![discount]]);

    history.start("feature-5-examples", "feature-5");
    let examples = File::new("docs/examples.md", None, Some("# Examples\n"));
    let examples = step(
        days_ago(2),
        ben(),
        "Add examples to the text",
        vec![examples],
    );
    history.commit_step("feature-5-examples", examples);
    history.accept(&mut banner, SHOP, (ANNA, anna()), days_ago(1));
    vec![
        MergeRequest {
            description: "The basket says when the order arrives.\n\n- [x] Weekends are skipped",
            ..basket
        },
        checkout,
        catalog,
        banner,
        guide,
        MergeRequest {
            state: "closed",
            ..discount
        },
    ]
}

fn after_the_merge_requests(history: &mut History) {
    let now = days_ago(0) - Duration::hours(3);
    let bot = Signature::by(dependency_bot(), now);
    let text = readme("Sells things. Run its tests with `pnpm test`.");
    history.commit("Say how to run the tests", bot, text);
}

fn basket() -> Vec<Vec<Step>> {
    let first = files::basket(1);
    let is_new = |file: &File| file.old.is_none();
    let only_new = first.iter().filter(|file| is_new(file)).cloned().collect();
    let second = files::basket(2);
    let without_docs = second
        .iter()
        .filter(|file| !file.new_path.starts_with("docs/"));
    let without_docs = without_docs.cloned().collect();
    let at = |days, hours| days_ago(days) - Duration::hours(hours);
    vec![
        vec![
            step(
                at(4, 6),
                anna(),
                "Calculate the day of the delivery",
                only_new,
            ),
            step(
                at(4, 0),
                anna(),
                "Show the delivery date in the basket\n\n- The old date is gone\n- Prices have a `€`",
                first,
            ),
        ],
        vec![
            step(
                at(3, 2),
                ben(),
                "Give the number of workdays a name",
                without_docs,
            ),
            step(at(3, 0), anna(), "Write down when orders arrive", second),
        ],
    ]
}

fn catalog() -> Vec<Vec<Step>> {
    let files = files::catalog();
    let up_to = |count: usize| files[..count].to_vec();
    vec![vec![
        step(days_ago(6), ben(), "Raise some prices", up_to(1)),
        step(
            days_ago(5),
            ben(),
            "Rename the first half's fields",
            up_to(160),
        ),
        step(
            days_ago(4),
            anna(),
            "Rename the other fields",
            up_to(files.len()),
        ),
    ]]
}

fn guide() -> Vec<Vec<Step>> {
    let mut text = String::new();
    let messages = (1i64..).zip(messages::of_every_kind());
    let mut steps: Vec<Step> = messages
        .map(|(number, message)| {
            text += &format!("Paragraph {number}.\n\n");
            let author = match number % 3 {
                0 => ben(),
                1 => anna(),
                _ => dora_without_an_account(),
            };
            let file = File::new("docs/shop.md", None, Some(&text));
            step(days_ago(11 - number), author, &message, vec![file])
        })
        .collect();
    let second = steps.split_off(6);
    vec![steps, second]
}
