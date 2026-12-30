use serde::Serialize;

use crate::model::{DEVELOPER, MAINTAINER, MergeRequest, Project};

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    Merge,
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
}
