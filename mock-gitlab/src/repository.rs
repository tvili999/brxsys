use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap, HashSet},
};

use crate::{
    diff::File,
    model::{Time, sha},
};

pub const DEFAULT_BRANCH: &str = "main";
const SHORTEST_ID: usize = 7;

#[derive(Clone)]
pub struct Person {
    pub name: String,
    pub email: String,
}

#[derive(Clone)]
pub struct Signature {
    pub author: Person,
    pub authored_at: Time,
    pub committer: Person,
    pub committed_at: Time,
}

impl Signature {
    pub fn by(person: Person, at: Time) -> Self {
        Self {
            author: person.clone(),
            authored_at: at,
            committer: person,
            committed_at: at,
        }
    }
}

pub struct Commit {
    pub id: String,
    pub parents: Vec<String>,
    pub message: String,
    pub signature: Signature,
    pub changes_to_first_parent: Vec<File>,
}

pub struct Repository {
    project: u64,
    commits_after_their_parents: Vec<Commit>,
    index_by_id: HashMap<String, usize>,
    pub branches: BTreeMap<String, String>,
}

impl Repository {
    pub fn new(project: u64) -> Self {
        Self {
            project,
            commits_after_their_parents: Vec::new(),
            index_by_id: HashMap::new(),
            branches: BTreeMap::new(),
        }
    }

    pub fn commits(&self) -> &[Commit] {
        &self.commits_after_their_parents
    }

    pub fn is_empty(&self) -> bool {
        self.commits().is_empty()
    }

    pub fn newest_commit_at(&self) -> Option<Time> {
        let commits = self.commits().iter();
        commits.map(|commit| commit.signature.committed_at).max()
    }

    pub fn add_unreferenced(
        &mut self,
        parents: Vec<String>,
        message: &str,
        signature: Signature,
        changes: Vec<File>,
    ) -> String {
        let index = self.commits().len();
        let id = sha(&format!("commit {index} of project {}", self.project));
        self.index_by_id.insert(id.clone(), index);
        self.commits_after_their_parents.push(Commit {
            id: id.clone(),
            parents,
            message: message.to_owned(),
            signature,
            changes_to_first_parent: changes,
        });
        id
    }

    pub fn commit_to(
        &mut self,
        branch: &str,
        message: &str,
        signature: Signature,
        changes: Vec<File>,
    ) -> String {
        let parents = self.branches.get(branch).cloned().into_iter().collect();
        let id = self.add_unreferenced(parents, message, signature, changes);
        self.branches.insert(branch.to_owned(), id.clone());
        id
    }

    pub fn find(&self, name: &str) -> Option<&Commit> {
        self.index_of(name).map(|index| &self.commits()[index])
    }

    fn index_of(&self, name: &str) -> Option<usize> {
        let id = self.branches.get(name).map_or(name, String::as_str);
        let known = self.index_by_id.get(&id.to_ascii_lowercase()).copied();
        known.or_else(|| self.index_of_shortened(name))
    }

    fn index_of_shortened(&self, id: &str) -> Option<usize> {
        if id.len() < SHORTEST_ID {
            return None;
        }
        let id = id.to_ascii_lowercase();
        let mut matching =
            (0..self.commits().len()).filter(|&at| self.commits()[at].id.starts_with(&id));
        matching.next().filter(|_| matching.next().is_none())
    }

    fn parents_of(&self, index: usize) -> impl Iterator<Item = usize> {
        let parents = self.commits()[index].parents.iter();
        parents.map(|id| self.index_by_id[id])
    }

    pub fn commits_between(&self, base: &str, head: &str) -> Vec<&Commit> {
        let before: HashSet<usize> = self.children_first(base).into_iter().collect();
        let mut indexes = self.children_first(head);
        indexes.retain(|index| !before.contains(index));
        let commits = indexes.into_iter();
        commits.map(|index| &self.commits()[index]).collect()
    }

    fn reachable_from(&self, tip: usize) -> HashSet<usize> {
        let mut found = HashSet::from([tip]);
        let mut waiting = vec![tip];
        while let Some(index) = waiting.pop() {
            waiting.extend(
                self.parents_of(index)
                    .filter(|&parent| found.insert(parent)),
            );
        }
        found
    }

    fn children_first(&self, tip: &str) -> Vec<usize> {
        let mut indexes: Vec<usize> = self
            .reachable_from(self.index_by_id[tip])
            .into_iter()
            .collect();
        indexes.sort_unstable_by_key(|&index| Reverse(index));
        indexes
    }
}
