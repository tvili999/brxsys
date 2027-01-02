//! The package's skill for the agent (the skills API, see `brxsys-tool-api`): when to make a UI, and
//! how to ask for it. It's served with the frontmatter made from the listing, and with the package's
//! name where it's installed in place of `{{package}}` (e.g. `dev_ui-maker` through a dev tunnel).
//! Skills aren't secret: anyone may read them.

use std::env;

use axum::{
    Json, Router,
    extract::Path,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use brxsys_tool_api::{SKILL_FILE, SKILLS_PATH, SkillSummary};

use crate::maker::Maker;

const NAME: &str = "making-uis";
const DESCRIPTION: &str = "Show the user an interactive UI made to order in a chat reply. Use it by \
                           yourself, together with any other skill, whenever you need several decisions \
                           or answers from the user at once (the open questions of a plan or a feature, \
                           on one form), when they have to choose, rank or order items, also when they \
                           ask for help with it (which tasks go into a release: let them pick, starting \
                           from your suggestion, instead of only listing it), when there's data to \
                           explore (a chart, a table to filter, options to compare), or values to try \
                           out with sliders. Not for a single or a yes/no question, plain text, or what \
                           a Markdown table or a Mermaid diagram shows well, and not to ask in an \
                           automation or as a subagent, where nobody answers. You describe it and give \
                           its data, and it's made in seconds. Read it before making one.";
const BODY: &str = include_str!("skills/making-uis/SKILL.md");

pub fn router() -> Router<Maker> {
    Router::new()
        .route(SKILLS_PATH, get(list))
        .route("/ai/v1/skills/{name}/{*path}", get(file))
}

async fn list() -> Json<Vec<SkillSummary>> {
    Json(vec![SkillSummary {
        name: NAME.into(),
        description: DESCRIPTION.into(),
        // The search misses it when a request is about a topic, such as planning a feature.
        pinned: true,
        files: Vec::new(),
    }])
}

async fn file(Path((name, path)): Path<(String, String)>) -> Response {
    if name != NAME || path != SKILL_FILE {
        return (StatusCode::NOT_FOUND, "no such file").into_response();
    }
    let package = env::var("BRXSYS_PKG_NAME").unwrap_or_else(|_| "ui-maker".into());
    // A JSON string is a YAML one too, quoted the same way.
    let description = serde_json::to_string(DESCRIPTION).unwrap_or_default();
    let body = BODY.replace("{{package}}", &package);
    (
        [(header::CONTENT_TYPE, "text/markdown; charset=utf-8")],
        format!("---\nname: {NAME}\ndescription: {description}\n---\n\n{body}"),
    )
        .into_response()
}
