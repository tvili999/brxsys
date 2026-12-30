use axum::{
    Json, Router,
    extract::State,
    http::{Method, StatusCode},
    routing::{get, put},
};
use brxsys_review_provider_api::{
    Blocked, Choice, MERGE_PATH, MERGING_PATH, Merge, Merged, Merging, Pipeline, PipelineState,
    REBASE_PATH, Rebase, State as ReviewState, Why,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    AppState,
    error::{Body, Query, Refusal},
    gitlab::{Failure, Refused, User as Account},
    reviews::{Asked, Commits, Opened, open},
    user::User,
};

const LONGEST_REASON: usize = 500;
const REBASE_FAILED: &str = "Rebase failed: ";

const NEWER_VERSION: &str = "There’s a newer version of this merge request, so nothing was done.";

pub fn router() -> Router<AppState> {
    Router::new()
        .route(MERGING_PATH, get(merging))
        .route(MERGE_PATH, put(merge))
        .route(REBASE_PATH, put(rebase))
}

async fn merging(
    user: User,
    State(state): State<AppState>,
    Query(asked): Query<Asked>,
) -> Result<Json<Merging>, Refusal> {
    let opened = open(user, &state, &asked.url).await?;
    Ok(Json(Standing::read(&opened).await?.merging()))
}

async fn merge(
    user: User,
    State(state): State<AppState>,
    Query(asked): Query<Asked>,
    Body(merge): Body<Merge>,
) -> Result<Json<Merging>, Refusal> {
    let opened = open(user, &state, &asked.url).await?;
    let mut standing = Standing::read(&opened).await?;
    if standing.is_merged() {
        return Ok(Json(standing.merging()));
    }
    let head = standing.head_of(&merge.version)?;
    let mut body = json!({
        "sha": head,
        "should_remove_source_branch": merge.delete_branch,
    });
    if !standing.squash().fixed {
        body["squash"] = merge.squash.into();
    }
    match standing.put("merge", body).await {
        Ok(merge_request) => standing.merge_request = merge_request,
        Err(Failure::Other(409)) => return Err(Refusal::outdated(NEWER_VERSION)),
        Err(failure) if is_about_the_merge_request(&failure) => {
            standing = standing.after_refusing(&merge.version, failure).await?;
        }
        Err(failure) => return Err(opened.refusal(failure)),
    }
    Ok(Json(standing.merging()))
}

async fn rebase(
    user: User,
    State(state): State<AppState>,
    Query(asked): Query<Asked>,
    Body(rebase): Body<Rebase>,
) -> Result<Json<Merging>, Refusal> {
    let opened = open(user, &state, &asked.url).await?;
    let mut standing = Standing::read(&opened).await?;
    standing.head_of(&rebase.version)?;
    if standing.is_rebasing() {
        return Ok(Json(standing.merging()));
    }
    match standing.put::<Value>("rebase", json!({})).await {
        Ok(_) => standing.merge_request.start_rebase(),
        Err(Failure::Forbidden) => {
            let error = "Only those who can push to the branch can rebase it.";
            return Err(Refusal::new(StatusCode::FORBIDDEN, error));
        }
        Err(failure @ Failure::Other(_)) => {
            let now = Standing::read(&opened).await.map_err(Refusal::unsure)?;
            if !now.is_rebasing() {
                return Err(opened.refusal(failure));
            }
            standing = now;
        }
        Err(failure) => return Err(opened.refusal(failure)),
    }
    Ok(Json(standing.merging()))
}

fn is_about_the_merge_request(failure: &Failure) -> bool {
    matches!(
        failure,
        Failure::Other(_) | Failure::Forbidden | Failure::Token(Refused::Unknown)
    )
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

    async fn put<T: serde::de::DeserializeOwned>(
        &self,
        what: &str,
        body: Value,
    ) -> Result<T, Failure> {
        let url = self.opened.url_in(self.merge_request.project_id, &[what]);
        self.opened.session.write(Method::PUT, url, body).await
    }

    async fn after_refusing(self, version: &str, failure: Failure) -> Result<Self, Refusal> {
        let now = Self::read(self.opened).await.map_err(Refusal::unsure)?;
        if now.is_merged() {
            return Ok(now);
        }
        now.head_of(version)?;
        let refuse = |status, said: String| Err(Refusal::new(status, said));
        if !now.merge_request.user.can_merge || !matches!(failure, Failure::Other(_)) {
            let target = &now.merge_request.target_branch;
            let said = format!("GitLab doesn’t let your account merge into {target}.");
            return refuse(StatusCode::FORBIDDEN, said);
        }
        if let Some(blocked) = now.blocked() {
            return refuse(StatusCode::CONFLICT, now.sentence(blocked));
        }
        match now.failed() {
            Some(said) => refuse(StatusCode::CONFLICT, said),
            None => Err(self.opened.refusal(failure)),
        }
    }

    fn is_merged(&self) -> bool {
        self.merge_request.state == "merged"
    }

    fn is_rebasing(&self) -> bool {
        self.merge_request.rebase_in_progress == Some(true)
    }

    fn version(&self) -> String {
        let commits = self.merge_request.diff_refs.as_ref();
        commits.map_or_else(String::new, Commits::name)
    }

    fn head_of(&self, version: &str) -> Result<&str, Refusal> {
        let commits = self.merge_request.diff_refs.as_ref();
        commits
            .filter(|commits| !version.is_empty() && commits.name() == version)
            .and_then(|commits| commits.head_sha.as_deref())
            .ok_or_else(|| Refusal::outdated(NEWER_VERSION))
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

    fn sentence(&self, blocked: Blocked) -> String {
        let target = &self.merge_request.target_branch;
        match blocked.why {
            Why::Behind => format!("It’s behind {target}, so it has to be rebased first."),
            Why::Rebasing => "It’s being rebased.".into(),
            Why::Checking => "GitLab is still checking whether it can be merged.".into(),
            Why::PipelineRunning => "Its pipeline is still running.".into(),
            Why::PipelineFailed => "Its pipeline failed.".into(),
            Why::Conflicts => format!("It has conflicts with {target}."),
            Why::Draft => "It’s still a draft.".into(),
            Why::Other => blocked.said.unwrap_or_default(),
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
    project_id: u64,
    state: String,
    #[serde(default)]
    draft: bool,
    target_branch: String,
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
    fn start_rebase(&mut self) {
        self.rebase_in_progress = Some(true);
        self.merge_error = None;
    }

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
