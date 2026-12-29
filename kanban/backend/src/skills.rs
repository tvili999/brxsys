//! The kanban's skills for the agent (the skills API, see `brxsys-tool-api`): how to work with
//! the kanban over its HTTP API from a VM, how to configure pipelines, and how an automation's
//! step session reads its task and reports. They're served with the frontmatter made from the
//! listing, and with the kanban's name where it's installed in place of `{{package}}`, so their
//! URLs are right (e.g. `dev_kanban` through a dev tunnel). Skills aren't secret: anyone may read
//! them.

use std::env;

use axum::{
    Json, Router,
    extract::Path,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use brxsys_tool_api::{SKILL_FILE, SKILLS_PATH, SkillSummary};

use crate::AppState;

/// The skill an automation's step session is told to read first (see `automations.rs`).
pub const STEP_SKILL: &str = "automation-step";

struct Shipped {
    name: &'static str,
    description: &'static str,
    /// `SKILL.md` without its frontmatter.
    body: &'static str,
    /// Its other files, by path.
    files: &'static [(&'static str, &'static str)],
}

const SKILLS: &[Shipped] = &[
    Shipped {
        name: "boards",
        description: "Reading and changing the kanban over its HTTP API with the brx_request \
                      tool: finding and reading tasks, creating, editing, \
                      moving and commenting on them, attaching metadata to them, and setting up folders, boards, columns, \
                      task types and the agent limits. Use when asked about tasks, tickets or \
                      boards on the kanban, or to change them.",
        body: include_str!("skills/boards/SKILL.md"),
        files: &[(
            "reference/api.md",
            include_str!("skills/boards/reference/api.md"),
        )],
    },
    Shipped {
        name: "pipelines",
        description: "Configuring the kanban's automations: each column's pipeline of agent \
                      steps, joins, moves and fails, read and saved as JSON over the HTTP API \
                      with brx_request; and reading automation runs and their steps to find out why one \
                      failed, looped or got stuck. Use when setting up, changing or debugging a \
                      kanban pipeline or automation.",
        body: include_str!("skills/pipelines/SKILL.md"),
        files: &[],
    },
    Shipped {
        name: STEP_SKILL,
        description: "For a session started by a kanban automation as one of its steps: how to \
                      read the task, the run and the earlier steps' sessions, and how to report \
                      the step's outcome so the automation goes on. Read it first in such a \
                      session.",
        body: include_str!("skills/automation-step/SKILL.md"),
        files: &[],
    },
];

pub fn router() -> Router<AppState> {
    Router::new()
        .route(SKILLS_PATH, get(list))
        .route("/ai/v1/skills/{name}/{*path}", get(file))
}

async fn list() -> Json<Vec<SkillSummary>> {
    Json(
        SKILLS
            .iter()
            .map(|skill| SkillSummary {
                name: skill.name.into(),
                description: skill.description.into(),
                pinned: false,
                files: skill.files.iter().map(|(path, _)| (*path).into()).collect(),
            })
            .collect(),
    )
}

async fn file(Path((name, path)): Path<(String, String)>) -> Response {
    let Some(skill) = SKILLS.iter().find(|skill| skill.name == name) else {
        return (StatusCode::NOT_FOUND, "no such skill").into_response();
    };
    let text = if path == SKILL_FILE {
        format!(
            "---\nname: {}\ndescription: {}\n---\n\n{}",
            skill.name,
            // A JSON string is a YAML one too, quoted the same way.
            serde_json::to_string(skill.description).unwrap_or_default(),
            skill.body,
        )
    } else if let Some((_, text)) = skill.files.iter().find(|(file, _)| *file == path) {
        (*text).to_owned()
    } else {
        return (StatusCode::NOT_FOUND, "no such file").into_response();
    };
    (
        [(header::CONTENT_TYPE, "text/markdown; charset=utf-8")],
        text.replace("{{package}}", &package()),
    )
        .into_response()
}

/// Its name where it's installed.
pub fn package() -> String {
    env::var("BRXSYS_PKG_NAME")
        .ok()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "kanban".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn served(name: &str, path: &str) -> (StatusCode, String) {
        let response = file(Path((name.into(), path.into()))).await;
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (status, String::from_utf8(body.to_vec()).unwrap())
    }

    #[tokio::test]
    async fn serves_the_skills_with_frontmatter_and_the_package_name() {
        for skill in SKILLS {
            assert!(skill.description.chars().count() <= 1024, "{}", skill.name);
            let (status, text) = served(skill.name, SKILL_FILE).await;
            assert_eq!(status, StatusCode::OK);
            assert!(text.starts_with(&format!("---\nname: {}\ndescription: \"", skill.name)));
            assert!(!text.contains("{{package}}"), "{}", skill.name);
            for (path, _) in skill.files {
                let (status, text) = served(skill.name, path).await;
                assert_eq!(status, StatusCode::OK);
                assert!(!text.contains("{{package}}"), "{}/{path}", skill.name);
            }
        }
        let (_, boards) = served("boards", SKILL_FILE).await;
        assert!(boards.contains(&format!("$BRX_URL/pkg/{}/api", package())));
        assert_eq!(served("boards", "nope.md").await.0, StatusCode::NOT_FOUND);
        assert_eq!(served("nope", SKILL_FILE).await.0, StatusCode::NOT_FOUND);
    }
}
