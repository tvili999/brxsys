use axum::{Json, Router, extract::State, routing::get};
use brxsys_review_provider_api::{
    Blocked, Choice, MERGING_PATH, Merged, Merging, Pipeline, PipelineState, State as ReviewState,
    Why,
};
use serde::Deserialize;

use crate::{
    AppState,
    error::{Query, Refusal},
    gitlab::User as Account,
    reviews::{Asked, Commits, Opened, open},
    user::User,
};

const LONGEST_REASON: usize = 500;
const REBASE_FAILED: &str = "Rebase failed: ";

pub fn router() -> Router<AppState> {
    Router::new().route(MERGING_PATH, get(merging))
}

async fn merging(
    user: User,
    State(state): State<AppState>,
    Query(asked): Query<Asked>,
) -> Result<Json<Merging>, Refusal> {
    let opened = open(user, &state, &asked.url).await?;
    Ok(Json(Standing::read(&opened).await?.merging()))
}

struct Standing<'a> {
    opened: &'a Opened<'a>,
    me: Account,
    project: Project,
    merge_request: MergeRequest,
}

impl<'a> Standing<'a> {
    async fn read(opened: &'a Opened<'a>) -> Result<Self, Refusal> {
        let session = &opened.session;
        let project = session.url(&["projects", &opened.at.project]);
        let mut merge_request = opened.url(&[]);
        merge_request
            .query_pairs_mut()
            .append_pair("include_diverged_commits_count", "true")
            .append_pair("include_rebase_in_progress", "true");
        let (me, project, merge_request) = tokio::try_join!(
            session.user(),
            session.get(&project),
            session.get(&merge_request),
        )
        .map_err(|failure| opened.refusal(failure))?;
        Ok(Self {
            opened,
            me,
            project,
            merge_request,
        })
    }

    fn is_rebasing(&self) -> bool {
        self.merge_request.rebase_in_progress == Some(true)
    }

    fn version(&self) -> String {
        let commits = self.merge_request.diff_refs.as_ref();
        commits.map_or_else(String::new, Commits::name)
    }

    fn pipeline(&self) -> Option<Pipeline> {
        let pipeline = self.merge_request.head_pipeline.as_ref()?;
        let server = &self.opened.server.address;
        let url = pipeline.web_url.as_ref();
        Some(Pipeline {
            state: pipeline.state()?,
            url: url.filter(|url| url.starts_with(server)).cloned(),
        })
    }

    fn squash(&self) -> Choice {
        let by_project = |on| Choice { on, fixed: true };
        match self.project.squash_option.as_deref() {
            Some("never") => by_project(false),
            Some("always") => by_project(true),
            _ => Choice {
                on: self.merge_request.squash,
                fixed: false,
            },
        }
    }

    fn delete_branch(&self) -> Choice {
        let merge_request = &self.merge_request;
        let on = merge_request
            .should_remove_source_branch
            .or(merge_request.force_remove_source_branch)
            .or(self.project.remove_source_branch_after_merge);
        Choice {
            on: on.unwrap_or(false),
            fixed: false,
        }
    }

    fn failed(&self) -> Option<String> {
        let said = self.merge_request.merge_error.as_deref()?.trim();
        let said = said.strip_prefix(REBASE_FAILED).unwrap_or(said);
        (!said.is_empty()).then(|| said.chars().take(LONGEST_REASON).collect())
    }

    fn blocked(&self) -> Option<Blocked> {
        let merge_request = &self.merge_request;
        let because = |why| Some(Blocked { why, said: None });
        let other = |said: &str| {
            Some(Blocked {
                why: Why::Other,
                said: Some(said.into()),
            })
        };
        match merge_request.state.as_str() {
            "opened" => {}
            "locked" => return because(Why::Checking),
            _ => return None,
        }
        if self.is_rebasing() {
            return because(Why::Rebasing);
        }
        match merge_request
            .detailed_merge_status
            .as_deref()
            .unwrap_or_default()
        {
            "mergeable" => None,
            "need_rebase" => because(Why::Behind),
            "unchecked" | "checking" | "preparing" | "approvals_syncing" => because(Why::Checking),
            "ci_still_running" => because(Why::PipelineRunning),
            "ci_must_pass" => match self.pipeline().map(|pipeline| pipeline.state) {
                Some(PipelineState::Running) => because(Why::PipelineRunning),
                Some(PipelineState::Failed) => because(Why::PipelineFailed),
                _ => other("A pipeline has to pass first."),
            },
            "conflict" => because(Why::Conflicts),
            "draft_status" => because(Why::Draft),
            "not_approved" => other("An approval is missing."),
            "requested_changes" => other("A reviewer asked for changes."),
            "discussions_not_resolved" => other("All discussions have to be resolved first."),
            "commits_status" => other("It has no commits, or its branch is gone."),
            "merge_request_blocked" => other("Another merge request has to be merged first."),
            "merge_time" => other("It can only be merged later, at the time that’s set in GitLab."),
            "status_checks_must_pass" => other("The status checks have to pass first."),
            "security_policy_violations" => other("It violates a security policy."),
            "jira_association_missing" => other("Its title has to name a Jira issue."),
            "title_regex" => other("Its title isn’t in the form that the project wants."),
            "locked_paths" => other("Someone else has locked files that it changes."),
            "locked_lfs_files" => other("Someone else has locked LFS files that it changes."),
            _ => other("It can’t be merged now. Look in GitLab for the reason."),
        }
    }

    fn merging(self) -> Merging {
        Merging {
            version: self.version(),
            state: match self.merge_request.state.as_str() {
                "merged" => ReviewState::Merged,
                "closed" => ReviewState::Closed,
                _ if self.merge_request.draft => ReviewState::Draft,
                _ => ReviewState::Open,
            },
            may_merge: self.merge_request.user.can_merge,
            blocked: self.blocked(),
            pipeline: self.pipeline(),
            behind: self.merge_request.diverged_commits_count,
            delete_branch: self.delete_branch(),
            squash: self.squash(),
            failed: self.failed(),
            merged: self.merge_request.merged(),
            me: self.me.name,
        }
    }
}

#[derive(Deserialize)]
struct Project {
    squash_option: Option<String>,
    remove_source_branch_after_merge: Option<bool>,
}

#[derive(Deserialize)]
struct MergeRequest {
    state: String,
    #[serde(default)]
    draft: bool,
    diff_refs: Option<Commits>,
    detailed_merge_status: Option<String>,
    head_pipeline: Option<HeadPipeline>,
    diverged_commits_count: Option<u32>,
    rebase_in_progress: Option<bool>,
    merge_error: Option<String>,
    #[serde(default)]
    squash: bool,
    should_remove_source_branch: Option<bool>,
    force_remove_source_branch: Option<bool>,
    merge_user: Option<Person>,
    merged_by: Option<Person>,
    merged_at: Option<String>,
    #[serde(default)]
    user: Rights,
}

#[derive(Default, Deserialize)]
struct Rights {
    #[serde(default)]
    can_merge: bool,
}

#[derive(Deserialize)]
struct Person {
    name: String,
}

impl MergeRequest {
    fn merged(self) -> Option<Merged> {
        if self.state != "merged" {
            return None;
        }
        let by = self.merge_user.or(self.merged_by)?;
        Some(Merged {
            by: by.name,
            at: self.merged_at?,
        })
    }
}

#[derive(Deserialize)]
struct HeadPipeline {
    status: String,
    web_url: Option<String>,
}

impl HeadPipeline {
    fn state(&self) -> Option<PipelineState> {
        match self.status.as_str() {
            "success" => Some(PipelineState::Passed),
            "failed" => Some(PipelineState::Failed),
            "created"
            | "waiting_for_resource"
            | "preparing"
            | "pending"
            | "running"
            | "canceling"
            | "scheduled" => Some(PipelineState::Running),
            _ => None,
        }
    }
}
