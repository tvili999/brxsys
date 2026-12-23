//! The package's skills for the agent (the skills API, see `brxsys-tool-api`): how to work on an
//! environment's desktop. They're served with the frontmatter made from the listing, and with the
//! package's name where it's installed in place of `{{package}}`, so their URLs are right (e.g.
//! `dev_computer-use` through a dev tunnel). Skills aren't secret: anyone may read them.

use axum::{
    Json, Router,
    extract::Path,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use brxsys_tool_api::{SKILL_FILE, SKILLS_PATH, SkillSummary};

use crate::{AppState, system::package};

struct Shipped {
    name: &'static str,
    description: &'static str,
    pinned: bool,
    /// `SKILL.md` without its frontmatter.
    body: &'static str,
    /// Its other files, by path.
    files: &'static [(&'static str, &'static str)],
}

const SKILLS: &[Shipped] = &[Shipped {
    name: "computer-use",
    description: "Working on an environment's desktop for the user, who watches its screen on the \
                  computer-use page: the shell first, then the browser, then the screen, and \
                  asking before purchases, sending messages or entering credentials. Read it \
                  before doing anything on a desktop.",
    pinned: false,
    body: include_str!("skills/computer-use/SKILL.md"),
    files: &[],
}];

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
                pinned: skill.pinned,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn serves_skill_md_with_frontmatter() {
        let response = file(Path(("computer-use".into(), SKILL_FILE.into()))).await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let text = String::from_utf8(body.to_vec()).unwrap();
        assert!(text.starts_with("---\nname: computer-use\ndescription: \"Working on"));
        assert!(!text.contains("{{package}}"));
        assert!(text.contains(&format!("/pages/{}/", package())));

        let missing = file(Path(("computer-use".into(), "nope.md".into()))).await;
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        let missing = file(Path(("nope".into(), SKILL_FILE.into()))).await;
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    }
}
