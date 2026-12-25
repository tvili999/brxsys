//! The package's skills for the agent (the skills API, see `brxsys-tool-api`): how to work on an
//! environment's desktop. They're served with the frontmatter made from the listing, and with the
//! package's name where it's installed in place of `{{package}}`, so their URLs are right (e.g.
//! `dev_computer-use` through a dev tunnel). Skills aren't secret: anyone may read them.
//!
//! The skill's helper scripts are its files too, and `/api/scripts.tar` serves them as one archive
//! for its setup command to fetch into an environment.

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
                  computer-use page: the shell for local work, the browser for websites, \
                  carefully and at a person's pace, then the screen, and asking before \
                  purchases, sending messages or entering credentials. Read it before doing \
                  anything on a desktop or a website.",
    pinned: false,
    body: include_str!("skills/computer-use/SKILL.md"),
    files: SCRIPTS,
}];

/// The helper scripts, by path in the skill, as `setup.sh` expects them next to it.
const SCRIPTS: &[(&str, &str)] = &[
    (
        "scripts/setup.sh",
        include_str!("skills/computer-use/scripts/setup.sh"),
    ),
    (
        "scripts/desk",
        include_str!("skills/computer-use/scripts/desk"),
    ),
    (
        "scripts/web",
        include_str!("skills/computer-use/scripts/web"),
    ),
];

pub fn router() -> Router<AppState> {
    Router::new()
        .route(SKILLS_PATH, get(list))
        .route("/ai/v1/skills/{name}/{*path}", get(file))
}

/// The app's API part: the scripts' archive.
pub fn api() -> Router<AppState> {
    Router::new().route("/scripts.tar", get(scripts))
}

/// The helper scripts as an uncompressed tar, flat (`setup.sh`, `desk`, `web`) and executable.
async fn scripts() -> Response {
    let files = SCRIPTS
        .iter()
        .map(|(path, text)| (path.trim_start_matches("scripts/"), text.as_bytes()));
    (
        [
            (header::CONTENT_TYPE, "application/x-tar"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        tar(files),
    )
        .into_response()
}

/// A ustar archive of regular files, owned by root, dated 0, mode 755: a few small files don't
/// need a crate.
fn tar<'a>(files: impl Iterator<Item = (&'a str, &'a [u8])>) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, data) in files {
        let size = format!("{:011o}\0", data.len());
        let mut header = [0u8; 512];
        let fields: [(usize, &[u8]); 10] = [
            (0, name.as_bytes()),
            (100, b"0000755\0"),
            (108, b"0000000\0"),
            (116, b"0000000\0"),
            (124, size.as_bytes()),
            (136, b"00000000000\0"),
            // The checksum's own field counts as spaces while it's summed.
            (148, b"        "),
            (156, b"0"),
            (257, b"ustar\x0000"),
            (265, b"root"),
        ];
        for (at, value) in fields {
            header[at..at + value.len()].copy_from_slice(value);
        }
        header[297..301].copy_from_slice(b"root");
        let sum: u32 = header.iter().map(|&b| u32::from(b)).sum();
        header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        out.extend_from_slice(&header);
        out.extend_from_slice(data);
        out.resize(out.len().next_multiple_of(512), 0);
    }
    // Two empty blocks end it.
    out.resize(out.len() + 1024, 0);
    out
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
    let kind = if path.ends_with(".md") {
        "text/markdown; charset=utf-8"
    } else {
        "text/plain; charset=utf-8"
    };
    (
        [(header::CONTENT_TYPE, kind)],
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
        assert!(text.contains(&format!("/pkg/{}/api/scripts.tar", package())));

        let missing = file(Path(("computer-use".into(), "nope.md".into()))).await;
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        let missing = file(Path(("nope".into(), SKILL_FILE.into()))).await;
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    }
}
