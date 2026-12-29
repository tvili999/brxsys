use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap, HashMap, HashSet},
};

use crate::{
    diff::File,
    model::{MergeRequest, Time, sha},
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

pub struct Tag {
    pub name: String,
    pub message: String,
    pub target: String,
    pub created_at: Option<Time>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Order {
    Chronological,
    Topological,
}

pub struct Repository {
    project: u64,
    commits_after_their_parents: Vec<Commit>,
    index_by_id: HashMap<String, usize>,
    pub branches: BTreeMap<String, String>,
    pub tags: Vec<Tag>,
}

impl Repository {
    pub fn new(project: u64) -> Self {
        Self {
            project,
            commits_after_their_parents: Vec::new(),
            index_by_id: HashMap::new(),
            branches: BTreeMap::new(),
            tags: Vec::new(),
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

    pub fn add_trial_merge(&mut self, merge_request: &MergeRequest, message: &str, by: Person) {
        let version = merge_request.latest();
        if merge_request.state != "opened" || version.files.is_empty() {
            return;
        }
        let target = self.branches[DEFAULT_BRANCH].clone();
        let newest = self.newest_commit_at().unwrap_or(merge_request.updated_at);
        self.add_unreferenced(
            vec![target, version.refs.head.clone()],
            message,
            Signature::by(by, newest.max(merge_request.updated_at)),
            version.files.clone(),
        );
    }

    pub fn find(&self, name: &str) -> Option<&Commit> {
        self.index_of(name).map(|index| &self.commits()[index])
    }

    fn index_of(&self, name: &str) -> Option<usize> {
        let tagged = || self.tags.iter().find(|tag| tag.name == name);
        let id = tagged()
            .map(|tag| &tag.target)
            .or_else(|| self.branches.get(name))
            .map_or(name, String::as_str);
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

    pub fn log(&self, name: &str, order: Order) -> Vec<&Commit> {
        self.walk(self.index_of(name).into_iter().collect(), order)
    }

    pub fn log_of_everything(&self, order: Order) -> Vec<&Commit> {
        let all = 0..self.commits().len();
        let parents: HashSet<usize> = all.clone().flat_map(|at| self.parents_of(at)).collect();
        self.walk(all.filter(|at| !parents.contains(at)).collect(), order)
    }

    pub fn commits_between(&self, base: &str, head: &str) -> Vec<&Commit> {
        let before: HashSet<&str> = self
            .log(base, Order::Chronological)
            .into_iter()
            .map(|commit| commit.id.as_str())
            .collect();
        let mut commits = self.log(head, Order::Topological);
        commits.retain(|commit| !before.contains(commit.id.as_str()));
        commits
    }

    fn walk(&self, tips: Vec<usize>, order: Order) -> Vec<&Commit> {
        let chronological = self.newest_first(tips.clone());
        let indexes = match order {
            Order::Chronological => chronological,
            Order::Topological => self.children_first(&tips, &chronological),
        };
        let commits = indexes.into_iter();
        commits.map(|index| &self.commits()[index]).collect()
    }

    fn newest_first(&self, tips: Vec<usize>) -> Vec<usize> {
        let dated = |index: usize| (self.commits()[index].signature.committed_at, index);
        let mut seen: HashSet<usize> = tips.iter().copied().collect();
        let mut waiting: BinaryHeap<(Time, usize)> = tips.into_iter().map(dated).collect();
        let mut found = Vec::new();
        while let Some((_, index)) = waiting.pop() {
            found.push(index);
            for parent in self.parents_of(index) {
                if seen.insert(parent) {
                    waiting.push(dated(parent));
                }
            }
        }
        found
    }

    fn children_first(&self, tips: &[usize], reachable: &[usize]) -> Vec<usize> {
        let mut unseen_children: HashMap<usize, usize> = HashMap::new();
        for parent in reachable.iter().flat_map(|&index| self.parents_of(index)) {
            *unseen_children.entry(parent).or_default() += 1;
        }
        let mut ready = tips.to_vec();
        ready.retain(|tip| !unseen_children.contains_key(tip));
        ready.sort_by_key(|&index| (self.commits()[index].signature.committed_at, Reverse(index)));
        let mut found = Vec::new();
        while let Some(index) = ready.pop() {
            found.push(index);
            for parent in self.parents_of(index) {
                let unseen = unseen_children.entry(parent).or_default();
                *unseen -= 1;
                if *unseen == 0 {
                    ready.push(parent);
                }
            }
        }
        found
    }
}
