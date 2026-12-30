use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::model::{MergeRequest, Project, Time, time};

const FIRST_ID: u64 = 7_000_000;

#[derive(Clone, Copy, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Running,
    Success,
    Failed,
}

#[derive(Clone, Copy)]
pub struct Pipeline {
    pub status: Status,
    pub since: Time,
}

impl MergeRequest {
    pub fn pipeline_status(&self) -> Option<Status> {
        self.latest().pipeline.map(|pipeline| pipeline.status)
    }

    pub fn head_pipeline_json(&self, project: &Project, url: &str) -> Value {
        let version = self.latest();
        let Some(pipeline) = version.pipeline else {
            return Value::Null;
        };
        let id = FIRST_ID + version.id;
        let ended = pipeline.status != Status::Running;
        let took = pipeline.since - version.created_at;
        json!({
            "id": id,
            "iid": id,
            "project_id": project.id,
            "sha": version.refs.head,
            "ref": self.source_branch,
            "status": pipeline.status,
            "source": "push",
            "tag": false,
            "created_at": time(version.created_at),
            "started_at": time(version.created_at),
            "updated_at": time(pipeline.since),
            "finished_at": ended.then(|| time(pipeline.since)),
            "duration": ended.then(|| took.num_seconds()),
            "web_url": format!("{url}/{}/-/pipelines/{id}", project.path),
        })
    }
}
