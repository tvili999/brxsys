//! The wiki's skills for the agent (the skills API, see `brxsys-tool-api`): following what the wiki
//! says, remembering things in it, and writing to it. They're served with the frontmatter made from
//! the listing, and with the wiki's name where it's installed in place of `{{package}}`, so their
//! calls and links are right (e.g. `dev_wiki` through a dev tunnel). Skills aren't secret: anyone may
//! read them.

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
    /// Whether every session sees its name and description, without searching for it.
    pinned: bool,
    /// `SKILL.md` without its frontmatter.
    body: &'static str,
}

const SKILLS: &[Shipped] = &[
    Shipped {
        name: "using",
        description: "The wiki has what the user and the team have to say about how things \
                      should be done. Search it often with {{package}}_search: when you start \
                      something, and before each plan, choice or action that there may be a \
                      preference or a rule for. Search for what you're about to do, not only the \
                      topic's name. Read the rules that fit, starting from the Guides page. \
                      Before you hand over a result, check it against them, and fix what doesn't \
                      match or say why it differs. When the user asks you to do something \
                      differently, think about whether it would hold for other work too. If so, \
                      write it as a general guideline on a page titled [Draft], or extend the \
                      draft that's there. You need no approval for drafts: just mention it. \
                      Change accepted guides only when the user asks you to edit the wiki. This \
                      skill also says how to search and to open pages.",
        pinned: true,
        body: include_str!("skills/using/SKILL.md"),
    },
    Shipped {
        name: "memory",
        description: "You have no memory of your own: when this conversation ends, you forget \
                      everything that isn't written down. The Memory page of the wiki is your \
                      memory, shared by all sessions. Look there when you start something, and \
                      before you ask or work out what may be known already. Note things as soon \
                      as you learn them, without asking: what the user wants remembered, \
                      corrections, preferences, decisions and why, what was hard to find out, \
                      and what went wrong. Correct what's no longer true. Everyone here can read \
                      it: no secrets or private things.",
        pinned: true,
        body: include_str!("skills/memory/SKILL.md"),
    },
    Shipped {
        name: "writing",
        description: "Writing to the wiki, the shared knowledge base of everyone on this system: \
                      finding where something belongs, extending and changing pages, making, \
                      naming, splitting, moving, deleting and restoring them, and what must never \
                      go into it. Use before any change to the wiki: a note, a draft of a rule, \
                      something to document, or when asked to correct or tidy it up.",
        pinned: false,
        body: include_str!("skills/writing/SKILL.md"),
    },
];

pub fn router() -> Router {
    Router::new()
        .route(SKILLS_PATH, get(list))
        .route(&format!("{SKILLS_PATH}/{{name}}/{{*path}}"), get(file))
}

async fn list() -> Json<Vec<SkillSummary>> {
    let package = own_name();
    Json(
        SKILLS
            .iter()
            .map(|skill| SkillSummary {
                name: skill.name.into(),
                description: skill.description.replace("{{package}}", &package),
                pinned: skill.pinned,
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
