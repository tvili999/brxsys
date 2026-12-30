use std::collections::HashMap;

use crate::{
    diff::File,
    repository::{Commit, Repository},
};

struct Tree<'a> {
    repository: &'a Repository,
    commit: &'a str,
    replayed: HashMap<&'a str, Option<&'a str>>,
}

impl Repository {
    pub fn changes_onto(&self, commit: &str, changes: &[File]) -> Option<Vec<File>> {
        Tree::at(self, commit).replay(changes)
    }

    pub fn commits_onto(&self, commit: &str, commits: &[&Commit]) -> Option<Vec<Commit>> {
        let mut tree = Tree::at(self, commit);
        let mut replayed = Vec::new();
        for commit in commits {
            let changes = tree.replay(&commit.changes_to_first_parent)?;
            if !changes.is_empty() {
                replayed.push(Commit {
                    changes_to_first_parent: changes,
                    ..(*commit).clone()
                });
            }
        }
        Some(replayed)
    }

    fn text_at(&self, commit: &str, path: &str) -> Option<&str> {
        let mut next = self.find(commit);
        while let Some(commit) = next {
            let changes = &commit.changes_to_first_parent;
            if let Some(file) = changes.iter().find(|file| file.new_path == path) {
                return file.new.as_deref();
            }
            if changes.iter().any(|file| file.old_path == path) {
                return None;
            }
            next = commit.parents.first().and_then(|id| self.find(id));
        }
        None
    }
}

impl<'a> Tree<'a> {
    fn at(repository: &'a Repository, commit: &'a str) -> Self {
        Self {
            repository,
            commit,
            replayed: HashMap::new(),
        }
    }

    fn text(&self, path: &str) -> Option<&'a str> {
        match self.replayed.get(path) {
            Some(text) => *text,
            None => self.repository.text_at(self.commit, path),
        }
    }

    fn already_has(&self, file: &File) -> bool {
        let moved = file.old_path != file.new_path;
        self.text(&file.new_path) == file.new.as_deref()
            && (!moved || self.text(&file.old_path).is_none())
    }

    fn is_as_before(&self, file: &File) -> bool {
        let moved = file.old_path != file.new_path;
        self.text(&file.old_path) == file.old.as_deref()
            && (!moved || self.text(&file.new_path).is_none())
    }

    fn replay(&mut self, changes: &'a [File]) -> Option<Vec<File>> {
        let mut missing = Vec::new();
        for file in changes {
            if self.already_has(file) {
                continue;
            }
            if !self.is_as_before(file) {
                return None;
            }
            missing.push(file);
        }
        for file in &missing {
            self.replayed.insert(&file.old_path, None);
        }
        for file in &missing {
            self.replayed.insert(&file.new_path, file.new.as_deref());
        }
        Some(missing.into_iter().cloned().collect())
    }
}
