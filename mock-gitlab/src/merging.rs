use serde::Serialize;

use crate::{
    model::{DEVELOPER, Gitlab, MAINTAINER, MergeRequest, Project},
    pipelines::Status,
    repository::DEFAULT_BRANCH,
};

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    Merge,
    RebaseMerge,
    Ff,
}

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SquashOption {
    Never,
    Always,
    DefaultOn,
    DefaultOff,
}

#[derive(Clone, Copy, Serialize)]
pub struct MergeSettings {
    #[serde(rename = "merge_method")]
    pub method: Method,
    pub squash_option: SquashOption,
    pub remove_source_branch_after_merge: bool,
    pub only_allow_merge_if_pipeline_succeeds: bool,
    pub only_allow_merge_if_all_discussions_are_resolved: bool,
    #[serde(skip)]
    pub developers_can_merge: bool,
}

impl Default for MergeSettings {
    fn default() -> Self {
        Self {
            method: Method::Merge,
            squash_option: SquashOption::DefaultOff,
            remove_source_branch_after_merge: true,
            only_allow_merge_if_pipeline_succeeds: false,
            only_allow_merge_if_all_discussions_are_resolved: false,
            developers_can_merge: true,
        }
    }
}

impl Project {
    pub fn can_merge(&self, user: Option<u64>) -> bool {
        let needed = if self.merging.developers_can_merge {
            DEVELOPER
        } else {
            MAINTAINER
        };
        self.level(user) >= needed
    }
}

impl MergeRequest {
    pub fn squash(&self, project: &Project) -> bool {
        let option = project.merging.squash_option;
        let by_default = matches!(option, SquashOption::Always | SquashOption::DefaultOn);
        self.squash.unwrap_or(by_default)
    }

    pub fn squash_on_merge(&self, project: &Project) -> bool {
        match project.merging.squash_option {
            SquashOption::Never => false,
            SquashOption::Always => true,
            SquashOption::DefaultOn | SquashOption::DefaultOff => self.squash(project),
        }
    }

    pub fn discussions_resolved(&self) -> bool {
        let mut discussions = self.discussions.iter();
        discussions.all(|discussion| !discussion.resolvable() || discussion.resolved())
    }

    fn has_no_commits(&self) -> bool {
        let refs = &self.latest().refs;
        refs.base == refs.head
    }
}

impl Gitlab {
    pub fn has_conflicts(&self, merge_request: &MergeRequest) -> bool {
        if merge_request.state != "opened" {
            return false;
        }
        let repository = &self.project(merge_request.project).repository;
        let changes = &merge_request.latest().files;
        merge_request.made_to_conflict || repository.changes_onto(DEFAULT_BRANCH, changes).is_none()
    }

    pub fn commits_behind(&self, merge_request: &MergeRequest) -> usize {
        let repository = &self.project(merge_request.project).repository;
        let source = repository.branches.get(&merge_request.source_branch);
        source.map_or(0, |head| {
            repository.commits_between(head, DEFAULT_BRANCH).len()
        })
    }

    pub fn detailed_merge_status<'a>(&self, merge_request: &'a MergeRequest) -> &'a str {
        let project = self.project(merge_request.project);
        let settings = project.merging;
        if merge_request.state != "opened" {
            return "not_open";
        }
        if let Some(status) = &merge_request.made_merge_status {
            return status;
        }
        if merge_request.draft {
            return "draft_status";
        }
        if merge_request.has_no_commits() {
            return "commits_status";
        }
        if settings.only_allow_merge_if_all_discussions_are_resolved
            && !merge_request.discussions_resolved()
        {
            return "discussions_not_resolved";
        }
        if self.has_conflicts(merge_request) {
            return "conflict";
        }
        if settings.method != Method::Merge && self.commits_behind(merge_request) > 0 {
            return "need_rebase";
        }
        if settings.only_allow_merge_if_pipeline_succeeds {
            return match merge_request.pipeline_status() {
                Some(Status::Success) => "mergeable",
                Some(Status::Running) => "ci_still_running",
                Some(Status::Failed) | None => "ci_must_pass",
            };
        }
        "mergeable"
    }
}
