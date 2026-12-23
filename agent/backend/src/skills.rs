//! Skills: written-down ways of doing kinds of tasks, as folders in the shared folder,
//! `/shared/agent/skills/<name>/`, in the Agent Skills format: a `SKILL.md` that starts with
//! frontmatter (`name`, `description`), and any files it points to. Pinned skills
//! (`pinned: true`) are in every run's system prompt; the rest are found with `skill_search` (see
//! `search.rs`). The model sees the tools as `skill_<name>`. Files go through the shared folder's
//! code, so the same paths are allowed.

pub mod search;

use brxsys_tool_api::{SkillSummary, ToolDefinition, ToolOutput};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::shared::{DeleteInput, EditInput, Shared, WriteInput};

/// What the tools' names start with.
pub const NAME: &str = "skill";
const SKILLS: &str = "/shared/agent/skills";
const SKILL_FILE: &str = "SKILL.md";
const MAX_NAME_LEN: usize = 64;
const MAX_DESCRIPTION_CHARS: usize = 1024;

/// Skills that come with the agent. They're put in place on start when missing, and never
/// overwritten, so changes to them stay.
const SHIPPED: &[(&str, &str)] = &[("skills", include_str!("skills/shipped/skills/SKILL.md"))];

const PROMPT: &str = "Skills are written-down ways of doing kinds of tasks, kept by you and the \
user: before a non-trivial task, find the skills for it with skill_search, read them with \
skill_view and follow them. Skills named <package>/<name> come from packages on the system and \
can't be changed.";
const PINNED_PROMPT: &str = "These skills are pinned, so you always see them:";

#[derive(Clone)]
pub struct Skills {
    shared: Shared,
}

/// A skill as the index has it.
#[derive(Debug, PartialEq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub pinned: bool,
}

#[derive(Deserialize, Debug)]
struct Frontmatter {
    name: String,
    description: String,
    #[serde(default)]
    pinned: bool,
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> ToolDefinition {
    ToolDefinition {
        name: name.into(),
        description: description.into(),
        input_schema: json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        }),
        requires_approval: false,
    }
}

pub fn definitions() -> Vec<ToolDefinition> {
    let name = json!({ "type": "string", "description": "The skill's name." });
    let own = json!({
        "type": "string",
        "description": "The skill's name; one of your own, not a package's.",
    });
    let path = |what: &str| {
        json!({
            "type": "string",
            "description": format!("A file of the skill, relative to its folder; {what}."),
        })
    };
    vec![
        tool(
            "search",
            "Find the skills for a task: say what the task is in a sentence or two, and get the \
             names of the skills that fit it, with why. Search before a non-trivial task, then \
             read what fits with skill_view.",
            json!({ "request": { "type": "string", "description": "The task you're about to do." } }),
            &["request"],
        ),
        tool(
            "view",
            "Read a skill, yours or a package's (<package>/<name>): its SKILL.md, followed by a \
             list of its other files, or one of those files with path.",
            json!({ "name": name, "path": path("SKILL.md by default") }),
            &["name"],
        ),
        tool(
            "write",
            "Write a file of a skill, replacing it if it's there. Writing SKILL.md makes the \
             skill if it's new; it must start with frontmatter with the skill's name and a \
             description. Follow the skills skill.",
            json!({
                "name": own,
                "path": path("SKILL.md by default"),
                "content": { "type": "string" },
            }),
            &["name", "content"],
        ),
        tool(
            "edit",
            "Replace text in a file of a skill. old_text must be in the file exactly once (give \
             enough of the surroundings to make it unique), unless replace_all is set, which \
             replaces every one. The text must match exactly, whitespace included.",
            json!({
                "name": own,
                "path": path("SKILL.md by default"),
                "old_text": { "type": "string" },
                "new_text": { "type": "string" },
                "replace_all": { "type": "boolean", "default": false },
            }),
            &["name", "old_text", "new_text"],
        ),
        tool(
            "delete",
            "Delete a skill with all its files, or one of its files (or folders) with path.",
            json!({ "name": own, "path": path("leave it out to delete the whole skill") }),
            &["name"],
        ),
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ViewInput {
    pub name: String,
    pub path: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SkillWriteInput {
    name: String,
    path: Option<String>,
    content: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SkillEditInput {
    name: String,
    path: Option<String>,
    old_text: String,
    new_text: String,
    #[serde(default)]
    replace_all: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SkillDeleteInput {
    name: String,
    path: Option<String>,
}

fn input<T: for<'de> Deserialize<'de>>(input: Value) -> Result<T, String> {
    serde_json::from_value(input).map_err(|err| format!("invalid input: {err}"))
}

impl Skills {
    pub fn new(shared: Shared) -> Self {
        Self { shared }
    }

    /// Puts the shipped skills in place where they're missing.
    pub fn install(&self) {
        for (name, content) in SHIPPED {
            if self.shared.exists(&folder(name)) {
                continue;
            }
            let write = WriteInput {
                path: file(name, SKILL_FILE),
                content: (*content).to_owned(),
            };
            match self.shared.write_file(write) {
                Ok(_) => tracing::info!(skill = name, "installed a skill"),
                Err(err) => tracing::warn!(skill = name, %err, "couldn't install a skill"),
            }
        }
    }

    /// Runs one of the tools, by its name without the prefix. Whatever goes wrong is its error.
    pub async fn call(&self, name: &str, input: Value) -> ToolOutput {
        let skills = self.clone();
        let name = name.to_owned();
        match tokio::task::spawn_blocking(move || skills.run(&name, input)).await {
            Ok(Ok(text)) => ToolOutput::text(text),
            Ok(Err(error)) => ToolOutput::error(error),
            Err(err) => ToolOutput::error(format!("the tool failed: {err}")),
        }
    }

    fn run(&self, name: &str, value: Value) -> Result<String, String> {
        match name {
            "view" => self.view(input(value)?),
            "write" => self.write(input(value)?),
            "edit" => self.edit(input(value)?),
            "delete" => self.delete(input(value)?),
            // It asks a model, so it's run with the providers (see `search.rs`).
            _ => Err(format!("there's no tool {NAME}_{name}")),
        }
    }

    /// What the system prompt says about skills, with the pinned ones.
    /// The system prompt's paragraph on skills, with the pinned ones: the agent's own, then the
    /// packages' (`packages`).
    pub async fn prompt(&self, packages: &[Skill]) -> String {
        let skills = self.clone();
        let index = tokio::task::spawn_blocking(move || skills.index())
            .await
            .unwrap_or_default();
        let pinned: Vec<_> = index
            .iter()
            .chain(packages)
            .filter(|skill| skill.pinned)
            .map(|skill| format!("- {}: {}", skill.name, skill.description))
            .collect();
        if pinned.is_empty() {
            return PROMPT.into();
        }
        format!("{PROMPT} {PINNED_PROMPT}\n{}", pinned.join("\n"))
    }

    /// The skills whose `SKILL.md` is right, by name.
    pub fn index(&self) -> Vec<Skill> {
        let names = self.shared.dirs(SKILLS).unwrap_or_else(|err| {
            tracing::warn!(%err, "couldn't list the skills");
            Vec::new()
        });
        names
            .into_iter()
            .filter_map(|name| {
                let text = self.shared.read_text(&file(&name, SKILL_FILE)).ok()?;
                match check(&name, &text) {
                    Ok(frontmatter) => Some(Skill {
                        name,
                        description: frontmatter.description.trim().to_owned(),
                        pinned: frontmatter.pinned,
                    }),
                    Err(err) => {
                        tracing::warn!(skill = name, %err, "leaving out a skill");
                        None
                    }
                }
            })
            .collect()
    }

    /// A skill that's there, by a name the model wrote.
    fn existing(&self, name: &str) -> Result<(), String> {
        check_name(name)?;
        if self.shared.exists(&file(name, SKILL_FILE)) {
            Ok(())
        } else {
            Err(format!("there's no skill {name}"))
        }
    }

    fn view(&self, input: ViewInput) -> Result<String, String> {
        self.existing(&input.name)?;
        let path = skill_path(input.path.as_deref())?;
        let text = self.shared.read_text(&file(&input.name, &path))?;
        if path != SKILL_FILE {
            return Ok(text);
        }
        let others: Vec<_> = self
            .shared
            .files(&folder(&input.name))?
            .into_iter()
            .filter(|file| file != SKILL_FILE)
            .collect();
        if others.is_empty() {
            return Ok(text);
        }
        Ok(format!(
            "{text}\n\n[the skill's other files, read with path: {}]",
            others.join(", ")
        ))
    }

    fn write(&self, input: SkillWriteInput) -> Result<String, String> {
        check_name(&input.name)?;
        let path = skill_path(input.path.as_deref())?;
        if path == SKILL_FILE {
            check(&input.name, &input.content)?;
        } else {
            self.existing(&input.name)
                .map_err(|err| format!("{err}: write its {SKILL_FILE} first"))?;
        }
        self.shared.write_file(WriteInput {
            path: file(&input.name, &path),
            content: input.content,
        })
    }

    fn edit(&self, input: SkillEditInput) -> Result<String, String> {
        self.existing(&input.name)?;
        let path = skill_path(input.path.as_deref())?;
        let edit = EditInput {
            path: file(&input.name, &path),
            old_text: input.old_text,
            new_text: input.new_text,
            replace_all: input.replace_all,
        };
        if path == SKILL_FILE {
            self.shared
                .edit_file(edit, |text| check(&input.name, text).map(|_| ()))
        } else {
            self.shared.edit_file(edit, |_| Ok(()))
        }
    }

    fn delete(&self, input: SkillDeleteInput) -> Result<String, String> {
        check_name(&input.name)?;
        let path = match input.path.as_deref() {
            None => folder(&input.name),
            Some(path) => match skill_path(Some(path))? {
                path if path == SKILL_FILE => {
                    return Err(format!(
                        "{SKILL_FILE} is the skill: leave out path to delete the whole skill"
                    ));
                }
                path => file(&input.name, &path),
            },
        };
        if !self.shared.exists(&path) {
            return Err(match input.path {
                None => format!("there's no skill {}", input.name),
                Some(path) => format!("the skill {} has no {path}", input.name),
            });
        }
        self.shared.delete(DeleteInput {
            path,
            recursive: true,
        })
    }
}

fn folder(name: &str) -> String {
    format!("{SKILLS}/{name}")
}

fn file(name: &str, path: &str) -> String {
    format!("{SKILLS}/{name}/{path}")
}

fn check_name(name: &str) -> Result<(), String> {
    if name.contains('/') {
        return Err(format!(
            "{name} is a package's skill: it can only be read. Write a skill of your own for \
             what it's missing"
        ));
    }
    if valid_name(name) {
        Ok(())
    } else {
        Err(format!(
            "{name:?} isn't a skill name: lowercase letters, digits and single hyphens, at most \
             {MAX_NAME_LEN}"
        ))
    }
}

/// Lowercase letters, digits and single hyphens, at most [`MAX_NAME_LEN`]. Packages' UIs are named
/// so too (see `uis.rs`).
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME_LEN
        && name.split('-').all(|part| {
            !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        })
}

/// A path in a skill: relative, and staying in it.
fn skill_path(path: Option<&str>) -> Result<String, String> {
    let Some(path) = path else {
        return Ok(SKILL_FILE.into());
    };
    let parts: Vec<_> = path.split('/').filter(|part| !part.is_empty() && *part != ".").collect();
    if path.starts_with('/') || parts.is_empty() || parts.contains(&"..") {
        return Err(format!(
            "{path:?} isn't a path in the skill: write it relative to the skill's folder"
        ));
    }
    Ok(parts.join("/"))
}

/// Checks a skill's `SKILL.md`: frontmatter with its name and a description.
/// Whether a package's skill, as it lists it, is one the agent takes.
pub fn check_summary(skill: &SkillSummary) -> Result<(), String> {
    check_name(&skill.name)?;
    check_description(&skill.description)?;
    for file in &skill.files {
        skill_path(Some(file))?;
    }
    Ok(())
}

fn check_description(description: &str) -> Result<(), String> {
    let description = description.trim();
    if description.is_empty() {
        return Err("the description is empty".into());
    }
    if description.chars().count() > MAX_DESCRIPTION_CHARS {
        return Err(format!(
            "the description is longer than {MAX_DESCRIPTION_CHARS} characters"
        ));
    }
    Ok(())
}

fn check(name: &str, text: &str) -> Result<Frontmatter, String> {
    let frontmatter: Frontmatter = serde_saphyr::from_str(frontmatter(text)?)
        .map_err(|err| format!("the frontmatter isn't right: {err}"))?;
    if frontmatter.name != name {
        return Err(format!(
            "the frontmatter's name is {:?}, but the skill is {name:?}",
            frontmatter.name
        ));
    }
    check_description(&frontmatter.description)
        .map_err(|err| format!("in the frontmatter, {err}"))?;
    Ok(frontmatter)
}

/// The YAML between the `---` lines a `SKILL.md` starts with.
fn frontmatter(text: &str) -> Result<&str, String> {
    let missing = || {
        format!(
            "{SKILL_FILE} must start with frontmatter: a --- line, name and description, and \
             another --- line"
        )
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.split_inclusive('\n');
    if lines.next().map(str::trim_end) != Some("---") {
        return Err(missing());
    }
    let start = text.find('\n').ok_or_else(missing)? + 1;
    let mut end = start;
    for line in lines {
        if line.trim_end() == "---" {
            return Ok(&text[start..end]);
        }
        end += line.len();
    }
    Err(missing())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn skills() -> (tempfile::TempDir, Skills) {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("shared")).unwrap();
        let skills = Skills::new(Shared::new(dir.path().join("shared")));
        (dir, skills)
    }

    fn skill_md(name: &str, description: &str) -> String {
        format!("---\nname: {name}\ndescription: {description}\n---\n\n# Body\n")
    }

    #[test]
    fn checks_skill_files() {
        assert!(check("a", &skill_md("a", "Does a.")).is_ok());
        let folded = "---\r\nname: a\r\ndescription: >-\r\n  Does\r\n  a.\r\npinned: true\r\n---\r\n";
        let frontmatter = check("a", folded).unwrap();
        assert_eq!((frontmatter.description.as_str(), frontmatter.pinned), ("Does a.", true));
        assert!(check("a", &skill_md("b", "Does a.")).unwrap_err().contains("but the skill"));
        assert!(check("a", &skill_md("a", "''")).unwrap_err().contains("empty"));
        assert!(check("a", "# No frontmatter").unwrap_err().contains("must start"));
        assert!(check("a", "---\nname: a\n").unwrap_err().contains("must start"));

        for name in ["deploy", "postgres-backup-2"] {
            assert!(check_name(name).is_ok(), "{name}");
        }
        for name in ["", "Deploy", "a--b", "-a", "a/b", "a_b", &"a".repeat(65)] {
            assert!(check_name(name).is_err(), "{name}");
        }
        assert_eq!(skill_path(Some("./ref//api.md")), Ok("ref/api.md".into()));
        for path in ["/etc/passwd", "../other/SKILL.md", "", "."] {
            assert!(skill_path(Some(path)).is_err(), "{path}");
        }
    }

    #[test]
    fn writes_views_and_deletes_skills() {
        let (_dir, skills) = skills();
        let run = |name: &str, input: Value| skills.run(name, input);

        let extra = json!({"name": "deploy", "path": "ref/api.md", "content": "API"});
        assert!(run("write", extra.clone()).unwrap_err().contains("write its SKILL.md first"));
        let bad = json!({"name": "deploy", "content": "no frontmatter"});
        assert!(run("write", bad).is_err());
        let good = json!({"name": "deploy", "content": skill_md("deploy", "Deploys.")});
        assert!(run("write", good).is_ok());
        assert!(run("write", extra).is_ok());

        let view = run("view", json!({"name": "deploy"})).unwrap();
        assert!(view.starts_with("---\nname: deploy") && view.ends_with("read with path: ref/api.md]"));
        assert_eq!(run("view", json!({"name": "deploy", "path": "ref/api.md"})), Ok("API".into()));
        assert!(run("view", json!({"name": "other"})).unwrap_err().contains("no skill"));

        // An edit that breaks the frontmatter isn't made.
        let rename = json!({"name": "deploy", "old_text": "name: deploy", "new_text": "name: x"});
        assert!(run("edit", rename).unwrap_err().contains("but the skill"));
        let edit = json!({"name": "deploy", "old_text": "Deploys.", "new_text": "Deploys packages."});
        assert!(run("edit", edit).is_ok());
        assert_eq!(
            skills.index(),
            [Skill { name: "deploy".into(), description: "Deploys packages.".into(), pinned: false }]
        );

        let skill_file = json!({"name": "deploy", "path": "SKILL.md"});
        assert!(run("delete", skill_file).unwrap_err().contains("whole skill"));
        assert!(run("delete", json!({"name": "deploy", "path": "ref"})).is_ok());
        assert!(run("delete", json!({"name": "deploy"})).is_ok());
        assert!(run("delete", json!({"name": "deploy"})).unwrap_err().contains("no skill"));
    }

    #[tokio::test]
    async fn installs_shipped_skills_and_pins_them() {
        let (_dir, skills) = skills();
        assert!(skills.index().is_empty());
        assert_eq!(skills.prompt(&[]).await, PROMPT);
        skills.install();
        let index = skills.index();
        assert_eq!(index.len(), SHIPPED.len());
        assert!(index.iter().all(|skill| skill.pinned));
        let prompt = skills.prompt(&[]).await;
        assert!(prompt.contains(PINNED_PROMPT) && prompt.contains("\n- skills: How skills work"));

        // Changed, it stays changed.
        let edit = json!({"name": "skills", "old_text": "\npinned: true\n", "new_text": "\npinned: false\n"});
        skills.run("edit", edit).unwrap();
        skills.install();
        assert!(!skills.index()[0].pinned);

        // A package's pinned skill is in it too; its others aren't.
        let package = |name: &str, pinned| Skill {
            name: name.into(),
            description: format!("About {name}."),
            pinned,
        };
        let prompt = skills
            .prompt(&[package("vault/secrets", true), package("vault/other", false)])
            .await;
        assert!(prompt.contains("\n- vault/secrets: About vault/secrets."));
        assert!(!prompt.contains("vault/other"));
    }

    #[test]
    fn checks_package_skills() {
        let summary = |name: &str, files: &[&str]| SkillSummary {
            name: name.into(),
            description: "Reading secrets.".into(),
            pinned: false,
            files: files.iter().map(|file| (*file).to_owned()).collect(),
        };
        assert!(check_summary(&summary("secrets", &["reference/api.md"])).is_ok());
        assert!(check_summary(&summary("Secrets", &[])).is_err());
        assert!(check_summary(&summary("secrets", &["../escape.md"])).is_err());
        let (_dir, skills) = skills();
        let write = json!({"name": "vault/secrets", "content": "x"});
        assert!(skills.run("write", write).unwrap_err().contains("can only be read"));
    }
}
