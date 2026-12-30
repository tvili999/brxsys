use chrono::Utc;
use serde::{Deserialize, Deserializer};

use crate::{
    error::{ApiError, ApiResult},
    model::MergeRequest,
    pipelines::{Pipeline, Status},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Situation {
    pipeline: Option<Status>,
    conflicts: Option<bool>,
    #[serde(default, deserialize_with = "sent_or_null")]
    detailed_merge_status: Option<Option<String>>,
}

fn sent_or_null<'de, D: Deserializer<'de>>(value: D) -> Result<Option<Option<String>>, D::Error> {
    Deserialize::deserialize(value).map(Some)
}

impl Situation {
    pub fn check(&self) -> ApiResult<()> {
        match self
            .detailed_merge_status
            .as_ref()
            .and_then(Option::as_deref)
        {
            Some("" | "mergeable") => Err(ApiError::invalid(
                "detailed_merge_status must be a reason not to merge, or null",
            )),
            _ => Ok(()),
        }
    }

    pub fn put(self, merge_request: &mut MergeRequest) {
        if let Some(status) = self.pipeline {
            let since = Utc::now();
            merge_request.latest_mut().pipeline = Some(Pipeline { status, since });
        }
        if let Some(conflicts) = self.conflicts {
            merge_request.made_to_conflict = conflicts;
        }
        if let Some(status) = self.detailed_merge_status {
            merge_request.made_merge_status = status;
        }
    }
}
