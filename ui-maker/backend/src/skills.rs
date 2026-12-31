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
const DESCRIPTION: &str = "Show the user an interactive UI made to order in a chat reply: a chart to \
                           explore, a table to filter, a comparison, or values to try out with \
                           sliders. Or have them answer one: several decisions on one form, or items \
                           to pick and put in order. You describe it and give its data, and it's made \
                           in seconds. Read it before making one.";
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
        pinned: false,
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
