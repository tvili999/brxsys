use std::collections::{HashMap, HashSet};

use axum::{
    Json, Router,
    extract::{Query, State},
    http::StatusCode,
    routing::{delete, get, put},
};
use brxsys_review_provider_api::{
    Blocked, Choice, MERGE_PATH, MERGING_PATH, Merge, Merged, Merging, Pipeline, PipelineState,
    REBASE_PATH, Rebase, State as ReviewState, Why,
};
use chrono::{SecondsFormat, Utc};

use crate::{
    api::{Asked, Refusal, Shared, find},
    samples::{HOST, Sample},
    user::User,
};

const ME: &str = "Anna Example";

type OfUser = (i64, u32);

#[derive(Default)]
pub struct Changes {
    merged: HashMap<OfUser, Merged>,
    rebased: HashSet<OfUser>,
}

impl Changes {
    pub fn put_on(&self, sample: &mut Sample, user: i64) {
        let at = (user, sample.number);
        if self.rebased.contains(&at) {
            sample.behind = 0;
            sample.rebased = true;
        }
        if let Some(merged) = self.merged.get(&at) {
            sample.state = ReviewState::Merged;
            sample.merged = Some(merged.clone());
        }
    }

    fn undo(&mut self, user: i64) {
        self.merged.retain(|(by, _), _| *by != user);
        self.rebased.retain(|(by, _)| *by != user);
    }
}

pub fn router() -> Router<Shared> {
    Router::new()
        .route(MERGING_PATH, get(merging))
        .route(MERGE_PATH, put(merge))
        .route(REBASE_PATH, put(rebase))
        .route("/api/changes", delete(undo))
}

async fn merging(
    user: User,
    State(memory): State<Shared>,
    Query(asked): Query<Asked>,
) -> Result<Json<Merging>, Refusal> {
    Ok(Json(find(user, &memory, &asked.url).await?.merging()))
}

async fn merge(
    user: User,
    State(memory): State<Shared>,
    Query(asked): Query<Asked>,
    Json(merge): Json<Merge>,
) -> Result<Json<Merging>, Refusal> {
    let mut sample = find(user, &memory, &asked.url).await?;
    if sample.state == ReviewState::Merged {
        return Ok(Json(sample.merging()));
    }
    if sample.version() != merge.version {
        return Err(Refusal::outdated());
    }
    if sample.state != ReviewState::Open || sample.behind > 0 {
        let error = format!("{HOST} doesn’t merge this as it is now.");
        return Err(Refusal::new(StatusCode::CONFLICT, error));
    }
    let merged = Merged {
        by: ME.into(),
        at: Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true),
    };
    let mut changes = memory.changes.lock().unwrap();
    let at = (user.0, sample.number);
    changes.merged.entry(at).or_insert(merged);
    changes.put_on(&mut sample, user.0);
    Ok(Json(sample.merging()))
}

async fn rebase(
    user: User,
    State(memory): State<Shared>,
    Query(asked): Query<Asked>,
    Json(rebase): Json<Rebase>,
) -> Result<Json<Merging>, Refusal> {
    let mut sample = find(user, &memory, &asked.url).await?;
    if sample.version() != rebase.version {
        return Err(Refusal::outdated());
    }
    if sample.behind > 0 {
        let mut changes = memory.changes.lock().unwrap();
        changes.rebased.insert((user.0, sample.number));
        changes.put_on(&mut sample, user.0);
    }
    Ok(Json(sample.merging()))
}

async fn undo(User(user): User, State(memory): State<Shared>) -> StatusCode {
    memory.changes.lock().unwrap().undo(user);
    StatusCode::NO_CONTENT
}

impl Sample {
    fn merging(&self) -> Merging {
        let choice = |on| Choice { on, fixed: false };
        Merging {
            version: self.version(),
            state: self.state,
            me: ME.into(),
            may_merge: true,
            blocked: self.blocked().map(|why| Blocked { why, said: None }),
            pipeline: Some(Pipeline {
                state: PipelineState::Passed,
                url: None,
            }),
            behind: Some(self.behind),
            delete_branch: choice(true),
            squash: choice(false),
            merged: self.merged.clone(),
            failed: None,
        }
    }

    fn blocked(&self) -> Option<Why> {
        match self.state {
            ReviewState::Draft => Some(Why::Draft),
            ReviewState::Open if self.behind > 0 => Some(Why::Behind),
            _ => None,
        }
    }
}
