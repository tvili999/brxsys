//! The vault's skills for the agent (the skills API, see `brxsys-tool-api`): how to get
//! credentials from the vault without leaking them. They're served with the frontmatter made from
//! the listing, and with the vault's name where it's installed in place of `{{package}}`, so their
//! URLs are right (e.g. `dev_vault` through a dev tunnel). Skills aren't secret: anyone may read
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
    name: "secrets",
    description: "Getting credentials (logins, passwords, tokens, API keys, SSH keys, one-time \
                  codes of a second factor) from the vault in a VM or a script with BRX_URL and \
                  BRX_API_KEY, storing a generated one for a while, asking the user for one with a \
                  form and showing them one in a reply, both without its value going through you, \
                  and keeping them out of the chat and of output. Read it before using, generating \
                  or showing a credential, or asking the user for one.",
    pinned: true,
    body: include_str!("skills/secrets/SKILL.md"),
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

/// Its name where it's installed.
fn package() -> String {
    env::var("BRXSYS_PKG_NAME")
        .ok()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "vault".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn serves_skill_md_with_frontmatter() {
        let response = file(Path(("secrets".into(), SKILL_FILE.into()))).await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let text = String::from_utf8(body.to_vec()).unwrap();
        assert!(text.starts_with("---\nname: secrets\ndescription: \"Getting credentials"));
        assert!(!text.contains("{{package}}"));
        assert!(text.contains(&format!("$BRX_URL/pkg/{}/api/v1", package())));
        assert!(text.contains(&format!("{}/show", package())));
        assert!(text.contains(&format!("{}/request", package())));

        let missing = file(Path(("secrets".into(), "nope.md".into()))).await;
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    }
}
