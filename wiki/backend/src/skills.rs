//! The wiki's skills for the agent (the skills API, see `brxsys-tool-api`): how to find and read
//! what's in the wiki, and how to write to it. They're served with the frontmatter made from the
//! listing, and with the wiki's name where it's installed in place of `{{package}}`, so their calls
//! and links are right (e.g. `dev_wiki` through a dev tunnel). Skills aren't secret: anyone may read
//! them.

use axum::{
    Json, Router,
    http::header::CONTENT_TYPE,
    response::{IntoResponse, Response},
    routing::get,
};
use brxsys_tool_api::{SKILL_FILE, SKILLS_PATH, SkillSummary};

use crate::{
    error::{ApiError, Path},
    user::own_name,
};

struct Shipped {
    name: &'static str,
    description: &'static str,
    /// `SKILL.md` without its frontmatter.
    body: &'static str,
}

const SKILLS: &[Shipped] = &[
    Shipped {
        name: "reading",
        description: "Finding and reading what's written down in the wiki, the shared knowledge \
                      base of everyone on this system: searching it well, opening a page or the \
                      tree of pages with brx_request, and linking the page an answer came from. \
                      Use when a wiki search isn't enough, or when asked what the wiki says about \
                      something.",
        body: include_str!("skills/reading/SKILL.md"),
    },
    Shipped {
        name: "writing",
        description: "Writing to the wiki, the shared knowledge base of everyone on this system: \
                      finding where something belongs, extending and changing pages, making, \
                      naming, splitting, moving, deleting and restoring them, and what must never \
                      go into it. Use whenever asked to write something down, note, document or \
                      remember it for others, or to correct or tidy up the wiki, and before any \
                      change to it.",
        body: include_str!("skills/writing/SKILL.md"),
    },
];

pub fn router() -> Router {
    Router::new()
        .route(SKILLS_PATH, get(list))
        .route(&format!("{SKILLS_PATH}/{{name}}/{{*path}}"), get(file))
}

async fn list() -> Json<Vec<SkillSummary>> {
    Json(
        SKILLS
            .iter()
            .map(|skill| SkillSummary {
                name: skill.name.into(),
                description: skill.description.into(),
                pinned: false,
                files: Vec::new(),
            })
            .collect(),
    )
}

async fn file(Path((name, path)): Path<(String, String)>) -> Result<Response, ApiError> {
    let skill = SKILLS
        .iter()
        .find(|skill| skill.name == name && path == SKILL_FILE)
        .ok_or(ApiError::NotFound)?;
    let text = format!(
        "---\nname: {}\ndescription: {}\n---\n\n{}",
        skill.name,
        // A JSON string is a YAML one too, quoted the same way.
        serde_json::to_string(skill.description).unwrap_or_default(),
        skill.body,
    );
    Ok((
        [(CONTENT_TYPE, "text/markdown; charset=utf-8")],
        text.replace("{{package}}", &own_name()),
    )
        .into_response())
}

#[cfg(test)]
mod tests;
