//! The sample data the mock starts with. All of it is made up.

mod discussions;
mod files;

use chrono::{Duration, Utc};

use crate::{
    diff::{File, between},
    model::{
        DEVELOPER, DiffRefs, Gitlab, MAINTAINER, MergeRequest, Project, Time, Token, User, Version,
    },
    repository::{DEFAULT_BRANCH, Repository, Signature},
};

const ANNA: u64 = 11;
const BEN: u64 = 12;
const CARA: u64 = 13;

const SHOP: &str = "example/platform/web/shop";

/// So that the times look the same relative to today whenever it's started.
fn days_ago(days: i64) -> Time {
    Utc::now() - Duration::days(days)
}

pub fn gitlab() -> Gitlab {
    let user = |id, username, name| User {
        id,
        username,
        name,
        created_at: days_ago(400),
    };
    let mut gitlab = Gitlab {
        users: vec![
            user(ANNA, "anna", "Anna Example"),
            user(BEN, "ben", "Ben Example"),
            user(CARA, "cara", "Cara Example"),
        ],
        tokens: tokens(),
        projects: projects(),
        merge_requests: merge_requests(),
        revision: 0,
        last_id: 1000,
    };
    for merge_request in 0..gitlab.merge_requests.len() {
        commit_versions(&mut gitlab, merge_request);
    }
    discussions::add(&mut gitlab);
    gitlab
}

fn projects() -> Vec<Project> {
    let project = |id, path, public, members: &[(u64, u8)], description, age| Project {
        id,
        path,
        public,
        members: members.to_vec(),
        description,
        created_at: days_ago(age),
        repository: Repository::new(id),
    };
    vec![
        project(
            101,
            SHOP,
            false,
            &[(ANNA, MAINTAINER), (BEN, DEVELOPER)],
            "The web shop",
            300,
        ),
        project(
            102,
            "example/platform/api",
            false,
            &[(BEN, DEVELOPER)],
            "What the shop talks to",
            200,
        ),
        project(
            103,
            "example/handbook",
            true,
            &[(ANNA, DEVELOPER)],
            "How we write",
            250,
        ),
    ]
}

fn commit_versions(gitlab: &mut Gitlab, merge_request: usize) {
    let merge_request = &mut gitlab.merge_requests[merge_request];
    let mut users = gitlab.users.iter();
    let author = users.find(|user| user.id == merge_request.author);
    let author = author.expect("ids come from the data").person();
    let mut projects = gitlab.projects.iter_mut();
    let project = projects.find(|it| it.id == merge_request.project);
    let repository = &mut project.expect("ids come from the data").repository;

    if repository.is_empty() {
        let signature = Signature::by(author.clone(), days_ago(60));
        repository.commit_to(DEFAULT_BRANCH, "Initial commit", signature, vec![]);
    }
    let base = repository.branches[DEFAULT_BRANCH].clone();
    let branch = &merge_request.source_branch;
    repository.branches.insert(branch.clone(), base.clone());
    let mut before: &[File] = &[];
    for version in &mut merge_request.versions {
        let changes = between(before, &version.files);
        if !changes.is_empty() {
            let signature = Signature::by(author.clone(), version.created_at);
            repository.commit_to(branch, merge_request.title, signature, changes);
        }
        version.refs = DiffRefs {
            base: base.clone(),
            start: base.clone(),
            head: repository.branches[branch].clone(),
        };
        before = &version.files;
    }
}

fn merge_requests() -> Vec<MergeRequest> {
    let basket = vec![files::basket(1), files::basket(2)];
    let shop = |iid, author, title, versions| merge_request(iid, 101, iid, author, title, versions);
    vec![
        MergeRequest {
            description: "The basket says when the order arrives.\n\n- [x] Weekends are skipped",
            ..shop(1, ANNA, "Show the delivery date in the basket", basket)
        },
        shop(2, BEN, "Prepare the new checkout", vec![vec![]]),
        shop(
            3,
            BEN,
            "Move the catalog to the new format",
            vec![files::catalog()],
        ),
        MergeRequest {
            state: "merged",
            ..shop(4, ANNA, "Remove the old banner", vec![files::banner()])
        },
        MergeRequest {
            draft: true,
            ..merge_request(
                5,
                102,
                1,
                BEN,
                "Draft: Limit the size of uploads",
                vec![files::uploads()],
            )
        },
        merge_request(
            6,
            103,
            1,
            ANNA,
            "Describe <code> & \"quotes\"",
            vec![files::handbook()],
        ),
        MergeRequest {
            locked: true,
            ..merge_request(
                7,
                103,
                2,
                ANNA,
                "Agree on the tone of the handbook",
                vec![files::handbook()],
            )
        },
    ]
}

/// `versions` are the files of each, oldest first.
fn merge_request(
    id: u64,
    project: u64,
    iid: u64,
    author: u64,
    title: &'static str,
    versions: Vec<Vec<File>>,
) -> MergeRequest {
    let version = |(at, files)| Version {
        id: id * 100 + at as u64,
        refs: DiffRefs {
            base: String::new(),
            start: String::new(),
            head: String::new(),
        },
        created_at: days_ago(5 - at as i64),
        files,
    };
    MergeRequest {
        id,
        iid,
        project,
        title,
        description: "",
        state: "opened",
        draft: false,
        locked: false,
        author,
        source_branch: format!("feature-{iid}"),
        created_at: days_ago(5),
        updated_at: days_ago(1),
        versions: (1..).zip(versions).map(version).collect(),
        discussions: vec![],
    }
}

fn tokens() -> Vec<Token> {
    let token = |id, value, name, user, scopes, expires_in, revoked| Token {
        id,
        value,
        name,
        user,
        scopes,
        created_at: days_ago(60),
        expires_at: (Utc::now() + Duration::days(expires_in)).date_naive(),
        revoked,
    };
    vec![
        token(1, "mock-anna", "comments", ANNA, &["api"], 200, false),
        token(
            2,
            "mock-anna-read",
            "only reads",
            ANNA,
            &["read_api"],
            200,
            false,
        ),
        token(
            3,
            "mock-anna-user",
            "only the user",
            ANNA,
            &["read_user"],
            200,
            false,
        ),
        token(4, "mock-anna-expired", "expired", ANNA, &["api"], -3, false),
        token(5, "mock-anna-revoked", "revoked", ANNA, &["api"], 200, true),
        token(6, "mock-ben", "comments", BEN, &["api"], 30, false),
        token(7, "mock-cara", "comments", CARA, &["api"], 5, false),
    ]
}
