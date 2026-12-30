use std::collections::{BTreeMap, HashMap};

use super::days_ago;
use crate::{
    diff::{File, between},
    model::{DiffRefs, MergeRequest, Merged, Time, Version},
    repository::{DEFAULT_BRANCH, Person, Repository, Signature, Tag},
};

pub struct History {
    pub repository: Repository,
    texts_on_default: BTreeMap<String, String>,
    changes_of_branches: HashMap<String, Vec<File>>,
}

pub struct Step {
    pub at: Time,
    pub author: Person,
    pub message: String,
    pub branch_changes_after_it: Vec<File>,
}

pub struct Opened {
    pub id: u64,
    pub iid: u64,
    pub author: u64,
    pub title: String,
    pub source_branch: String,
    pub steps_of_versions: Vec<Vec<Step>>,
}

pub fn step(at: Time, author: Person, message: &str, branch_changes_after_it: Vec<File>) -> Step {
    Step {
        at,
        author,
        message: message.to_owned(),
        branch_changes_after_it,
    }
}

pub fn texts_before(files: &[File]) -> Vec<(String, String)> {
    let old = files
        .iter()
        .filter_map(|file| Some((file.old_path.clone(), file.old.clone()?)));
    old.collect()
}

impl History {
    pub fn new(project: u64) -> Self {
        Self {
            repository: Repository::new(project),
            texts_on_default: BTreeMap::new(),
            changes_of_branches: HashMap::new(),
        }
    }

    pub fn commit(&mut self, message: &str, signature: Signature, texts: Vec<(String, String)>) {
        let changes = texts.into_iter().map(|(path, text)| {
            let old = self.texts_on_default.insert(path.clone(), text.clone());
            File::new(&path, old.as_deref(), Some(&text))
        });
        let changes = changes.collect();
        self.repository
            .commit_to(DEFAULT_BRANCH, message, signature, changes);
    }

    pub fn start(&mut self, branch: &str, from: &str) {
        let start = self.repository.branches[from].clone();
        self.repository.branches.insert(branch.to_owned(), start);
        self.changes_of_branches.insert(branch.to_owned(), vec![]);
    }

    pub fn commit_step(&mut self, branch: &str, step: Step) {
        let before = &self.changes_of_branches[branch];
        let changes = between(before, &step.branch_changes_after_it);
        let signature = Signature::by(step.author, step.at);
        self.repository
            .commit_to(branch, &step.message, signature, changes);
        self.changes_of_branches
            .insert(branch.to_owned(), step.branch_changes_after_it);
    }

    pub fn merge(&mut self, branch: &str, message: &str, signature: Signature) -> String {
        let changes = self.changes_of_branches[branch].clone();
        for file in &changes {
            self.texts_on_default.remove(&file.old_path);
            if let Some(text) = &file.new {
                self.texts_on_default
                    .insert(file.new_path.clone(), text.clone());
            }
        }
        let branches = &mut self.repository.branches;
        let parents = vec![branches[DEFAULT_BRANCH].clone(), branches[branch].clone()];
        let id = self
            .repository
            .add_unreferenced(parents, message, signature, changes);
        self.repository
            .branches
            .insert(DEFAULT_BRANCH.to_owned(), id.clone());
        id
    }

    pub fn tag(&mut self, name: &str, message: &str, created_at: Option<Time>) {
        self.repository.tags.push(Tag {
            name: name.to_owned(),
            message: message.to_owned(),
            target: self.repository.branches[DEFAULT_BRANCH].clone(),
            created_at,
        });
    }

    pub fn open(&mut self, project: u64, opened: Opened) -> MergeRequest {
        let branch = opened.source_branch;
        self.start(&branch, DEFAULT_BRANCH);
        let base = self.repository.branches[&branch].clone();
        let mut versions = Vec::new();
        for (number, steps) in (1..).zip(opened.steps_of_versions) {
            let pushed_at = steps.last().map_or(days_ago(5 - number), |step| step.at);
            for step in steps {
                self.commit_step(&branch, step);
            }
            versions.push(Version {
                id: opened.id * 100 + number as u64,
                refs: DiffRefs {
                    base: base.clone(),
                    start: base.clone(),
                    head: self.repository.branches[&branch].clone(),
                },
                created_at: pushed_at,
                files: self.changes_of_branches[&branch].clone(),
                pipeline: None,
            });
        }
        MergeRequest {
            id: opened.id,
            iid: opened.iid,
            project,
            title: opened.title,
            description: "",
            state: "opened",
            draft: false,
            locked: false,
            author: opened.author,
            source_branch: branch,
            merged: None,
            rebase: None,
            merge_error: None,
            squash: None,
            remove_source_branch: None,
            made_to_conflict: false,
            made_merge_status: None,
            created_at: days_ago(5),
            updated_at: days_ago(1),
            versions,
            discussions: vec![],
        }
    }

    pub fn accept(
        &mut self,
        merge_request: &mut MergeRequest,
        project: &str,
        (by, person): (u64, Person),
        at: Time,
    ) {
        let message = merge_request.merge_message(project);
        let commit = self.merge(
            &merge_request.source_branch,
            &message,
            Signature::by(person, at),
        );
        merge_request.state = "merged";
        merge_request.merged = Some(Merged {
            by,
            at,
            merge_commit: Some(commit),
            squash_commit: None,
        });
        merge_request.updated_at = at;
    }
}
