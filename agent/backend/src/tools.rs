//! A run's tools: the agent's own (see `shared.rs`, `skills.rs`, `transcripts.rs`, `brx.rs`,
//! `files.rs`, `folds/read.rs`, `uis.rs` and `agents.rs`), and those from packages (or dev tunnels) with the `brxsys.ai-tools` label, called
//! through the system's proxy (see `brxsys-tool-api`). Skills from packages with the
//! `brxsys.ai-skills` label come with them. They're looked up at the start of each run, so a run
//! has the same tools and skills throughout, and a package that doesn't answer is left out of it.

use std::{collections::HashSet, time::Duration};

use brxsys_provider_api::{ContentBlock, Effort, Tool};
use brxsys_tool_api::{
    CANCEL, Content, LABEL, SKILL_FILE, SKILLS_LABEL, SKILLS_PATH, SkillSummary, TOOLS_PATH,
    ToolCall, ToolDefinition, ToolOutput, VERSION,
};
use futures_util::future::join_all;
use reqwest::StatusCode;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use sqlx::SqlitePool;

use crate::{
    agents, brx, files, folds,
    images::{self, Block},
    providers::Providers,
    runs,
    shared::{self, Shared},
    skills::{self, Skill, Skills, ViewInput},
    system_api::SystemApi,
    transcripts, uis,
};

/// How long a package gets to list its tools.
const LIST_TIMEOUT: Duration = Duration::from_secs(5);
/// A call that takes longer is given up. Tools that wait (a shell command) wait less.
const CALL_TIMEOUT: Duration = Duration::from_secs(20 * 60);
/// How long a package gets to cancel a call the run gave up.
const CANCEL_TIMEOUT: Duration = Duration::from_secs(60);
/// What a tool's answer is cut to, for the model.
const MAX_OUTPUT_BYTES: usize = 100_000;
/// What the model takes as a tool's name.
const MAX_NAME_LEN: usize = 64;
/// The input field, added to every tool's, where the model says a call needs the user's approval,
/// and why. It's taken out before the call goes to its package.
pub const APPROVAL_FIELD: &str = "approval";
const APPROVAL_DESCRIPTION: &str = "Only when your instructions say this call needs the user's \
approval: why, in a short sentence they read before deciding. The call waits for their answer. \
Leave it out otherwise.";

/// What a subagent that wants to show a UI is told.
const NO_UIS: &str = "a subagent can't show UIs: no user sees its replies, and nobody would answer. \
Go on without: decide yourself, and say in your last message what you chose and what's still open.";

/// The tools that only read, by the agent's own source and by package: the only ones that run in a
/// spoken conversation with a session (see `voice/branch.rs`). A command in a shell isn't one, as it
/// can change anything.
const OWN_READS: [(&str, &[&str]); 5] = [
    (shared::NAME, &["list", "read_file", "search"]),
    (skills::NAME, &["search", "view"]),
    (transcripts::NAME, &["read"]),
    (files::NAME, &["view"]),
    (folds::read::NAME, &["read"]),
];
const PACKAGE_READS: [(&str, &[&str]); 2] = [
    ("environment", &["list", "read_file"]),
    ("wiki", &["search"]),
];
/// Starts the name of a package under development.
const DEV: &str = "dev_";

#[derive(Clone)]
pub struct Tools {
    /// The agent's database, for reading back sessions.
    db: SqlitePool,
    api: SystemApi,
    providers: Providers,
    shared: Shared,
    skills: Skills,
}

/// Who calls a tool: a session's run.
#[derive(Clone, Copy)]
pub struct Caller<'a> {
    pub session: i64,
    /// Whose session it is.
    pub user: i64,
    /// Nobody is there to answer what the run asks (see [`runs::Request::unattended`]).
    pub unattended: bool,
    /// The session's provider, model and effort, for tools that ask a model themselves.
    pub provider: &'a str,
    pub model: &'a str,
    pub effort: Option<Effort>,
    /// The id of the tool call.
    pub call: &'a str,
    /// What the run has, for tools that start runs (subagents).
    pub context: &'a runs::Context,
}

/// What kind of session the tools are for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kit {
    /// The user's own; `branches` when it works in branches, so that a subagent can be given the
    /// conversation (see `runs/side_job.rs`). Then, or when it has `folds`, it can read folded work back.
    Session { branches: bool, folds: bool },
    /// It gets no tools for starting subagents of its own, nor the one for showing UIs, which nobody
    /// would see.
    Subagent,
}

/// The tools a run has, and the skills of packages.
#[derive(Default)]
pub struct Toolset {
    tools: Vec<Entry>,
    /// By package, as each listed them (checked).
    skills: Vec<(String, SkillSummary)>,
}

struct Entry {
    /// As the model knows it: `<package>_<name>`, or `<prefix>_<name>` for the agent's own.
    name: String,
    source: Source,
    definition: ToolDefinition,
    /// Whether the model is given the approval field (it isn't when the tool always needs
    /// approval, or has a field of that name itself).
    asks: bool,
}

/// Where a tool comes from.
#[derive(Clone)]
enum Source {
    Own(Own),
    Package(String),
}

/// The agent's own tools, by what they work on.
#[derive(Clone, Copy, Debug)]
enum Own {
    Shared,
    Skills,
    Sessions,
    Brx,
    Files,
    Work,
    Uis,
    Agents,
}

impl Own {
    fn prefix(self) -> &'static str {
        match self {
            Self::Shared => shared::NAME,
            Self::Skills => skills::NAME,
            Self::Sessions => transcripts::NAME,
            Self::Brx => brx::NAME,
            Self::Files => files::NAME,
            Self::Work => folds::read::NAME,
            Self::Uis => uis::NAME,
            Self::Agents => agents::NAME,
        }
    }
}

impl Tools {
    pub fn new(
        db: SqlitePool,
        api: SystemApi,
        providers: Providers,
        shared: Shared,
        skills: Skills,
    ) -> Self {
        Self {
            db,
            api,
            providers,
            shared,
            skills,
        }
    }

    pub fn skills(&self) -> &Skills {
        &self.skills
    }

    pub fn providers(&self) -> &Providers {
        &self.providers
    }

    pub fn api(&self) -> &SystemApi {
        &self.api
    }

    pub fn db(&self) -> &SqlitePool {
        &self.db
    }

    /// The agent's own tools and those the packages have now, and the packages' skills. The tools for
    /// starting subagents list the models they can use.
    pub async fn discover(&self, kit: Kit) -> Toolset {
        let mut own = vec![
            (Own::Shared, shared::definitions()),
            (Own::Skills, skills::definitions()),
            (Own::Sessions, transcripts::definitions()),
            (Own::Brx, brx::definitions()),
            (Own::Files, files::definitions()),
        ];
        let providers = async {
            match kit {
                Kit::Subagent => None,
                Kit::Session { branches, .. } => Some((self.providers.list().await, branches)),
            }
        };
        let (tools, package_skills, providers) = tokio::join!(
            self.listed::<ToolDefinition>(LABEL, TOOLS_PATH),
            self.listed::<SkillSummary>(SKILLS_LABEL, SKILLS_PATH),
            providers,
        );
        if let Some((providers, branches)) = providers {
            own.push((Own::Agents, agents::definitions(&providers, branches)));
            own.push((Own::Uis, uis::definitions()));
        }
        if let Kit::Session { branches: true, .. } | Kit::Session { folds: true, .. } = kit {
            own.push((Own::Work, folds::read::definitions()));
        }
        let mut toolset = Toolset::new(own, tools);
        toolset.skills = package_skills
            .into_iter()
            .flat_map(|(package, list)| list.into_iter().map(move |skill| (package.clone(), skill)))
            .filter(|(package, skill)| match skills::check_summary(skill) {
                Ok(()) => true,
                Err(err) => {
                    tracing::warn!(package, skill = skill.name, err, "leaving out a skill");
                    false
                }
            })
            .collect();
        toolset
    }

    /// What each package with the label lists at the path: its tools, its skills or its UIs.
    pub async fn listed<T: DeserializeOwned>(&self, label: &str, path: &str) -> Vec<(String, Vec<T>)> {
        let Ok((url, token)) = self.api.system() else {
            return Vec::new();
        };
        let packages = match self.api.packages(label, VERSION).await {
            Ok(packages) => packages,
            Err(err) => {
                tracing::warn!(label, %err, "couldn't list the packages");
                return Vec::new();
            }
        };
        let lists = join_all(packages.into_iter().map(|package| async move {
            let list = self
                .api
                .http
                .get(format!("{url}/pkg/{}{path}", package.name))
                .timeout(LIST_TIMEOUT)
                .bearer_auth(token)
                .send()
                .await
                .and_then(reqwest::Response::error_for_status);
            let list = match list {
                Ok(response) => response.json::<Vec<T>>().await,
                Err(err) => Err(err),
            };
            match list {
                Ok(list) => Some((package.name, list)),
                Err(err) => {
                    tracing::warn!(package = package.name, path, %err, "a package didn't answer");
                    None
                }
            }
        }))
        .await;
        lists.into_iter().flatten().collect()
    }

    /// `skill_view`: a package's skill (`<package>/<name>`) from its package, else one of the
    /// agent's own.
    pub async fn view_skill(&self, toolset: &Toolset, input: Value) -> ToolOutput {
        let view: ViewInput = match serde_json::from_value(input.clone()) {
            Ok(view) => view,
            Err(err) => return ToolOutput::error(format!("invalid input: {err}")),
        };
        let Some((package, name)) = view.name.split_once('/') else {
            return self.skills.call("view", input).await;
        };
        let Some(skill) = toolset.package_skill(package, name) else {
            return ToolOutput::error(format!("there's no skill called {}", view.name));
        };
        let path = view.path.as_deref().unwrap_or(SKILL_FILE).trim_start_matches("./");
        if path != SKILL_FILE && !skill.files.iter().any(|file| file == path) {
            return ToolOutput::error(format!("{} has no file {path}", view.name));
        }
        match self.package_file(package, name, path).await {
            Ok(text) if path == SKILL_FILE && !skill.files.is_empty() => ToolOutput::text(format!(
                "{text}\n\n[the skill's other files, read with path: {}]",
                skill.files.join(", ")
            )),
            Ok(text) => ToolOutput::text(text),
            Err(err) => ToolOutput::error(format!("couldn't read {}: {err}", view.name)),
        }
    }

    async fn package_file(&self, package: &str, name: &str, path: &str) -> Result<String, String> {
        let (url, token) = self.api.system()?;
        let response = self
            .api
            .http
            .get(format!("{url}/pkg/{package}{SKILLS_PATH}/{name}/{path}"))
            .timeout(LIST_TIMEOUT)
            .bearer_auth(token)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|err| err.to_string())?;
        response.text().await.map_err(|err| err.to_string())
    }

    /// Runs one of the set's tools. Whatever goes wrong is the tool's error, for the model.
    pub async fn call(
        &self,
        toolset: &Toolset,
        name: &str,
        input: &Value,
        caller: &Caller<'_>,
    ) -> ToolOutput {
        let Some(entry) = toolset.tools.iter().find(|entry| entry.name == name) else {
            return ToolOutput::error(toolset.missing(name));
        };
        let input = entry.package_input(input);
        let package = match &entry.source {
            Source::Own(Own::Shared) if entry.definition.name == shared::SHARE_FILE => {
                return self.shared.share_file(&self.api, input).await;
            }
            Source::Own(Own::Shared) if entry.definition.name == shared::SAVE_FILE => {
                return self.shared.save_file(&self.api, input).await;
            }
            Source::Own(Own::Shared) => {
                return self.shared.call(&entry.definition.name, input).await;
            }
            Source::Own(Own::Skills) if entry.definition.name == "search" => {
                return skills::search::call(self, toolset, caller, input).await;
            }
            Source::Own(Own::Skills) if entry.definition.name == "view" => {
                return self.view_skill(toolset, input).await;
            }
            Source::Own(Own::Skills) => {
                return self.skills.call(&entry.definition.name, input).await;
            }
            Source::Own(Own::Sessions) => {
                return transcripts::call(&self.db, caller.user, &entry.definition.name, input)
                    .await;
            }
            Source::Own(Own::Brx) => {
                return brx::call(
                    &self.api,
                    caller.user,
                    caller.session,
                    &entry.definition.name,
                    input,
                )
                .await;
            }
            Source::Own(Own::Files) => {
                return files::call(&self.api, &entry.definition.name, input).await;
            }
            Source::Own(Own::Work) => {
                let (name, session) = (&entry.definition.name, caller.session);
                return folds::read::call(&self.db, session, name, input).await;
            }
            Source::Own(Own::Uis) => {
                return uis::call(self, caller, &entry.definition.name, input).await;
            }
            Source::Own(Own::Agents) => {
                return agents::call(caller, &entry.definition.name, input).await;
            }
            Source::Package(package) => package,
        };
        let output = self
            .send(package, &entry.definition.name, &input, caller)
            .await;
        output.unwrap_or_else(|err| {
            tracing::info!(tool = name, %err, "a tool call failed");
            ToolOutput::error(err)
        })
    }

    async fn send(
        &self,
        package: &str,
        name: &str,
        input: &Value,
        caller: &Caller<'_>,
    ) -> Result<ToolOutput, String> {
        let (url, token) = self.api.system()?;
        let call = ToolCall {
            input: input.clone(),
            session: caller.session.to_string(),
            user: Some(caller.user),
        };
        let response = self
            .api
            .http
            .post(format!("{url}/pkg/{package}{TOOLS_PATH}/{name}"))
            .timeout(CALL_TIMEOUT)
            .bearer_auth(token)
            .json(&call)
            .send()
            .await
            .map_err(|err| format!("couldn't reach {package}: {err}"))?;
        let status = response.status();
        if !status.is_success() {
            let body: Value = response.json().await.unwrap_or_default();
            return Err(body["error"]
                .as_str()
                .map_or_else(|| format!("{package} answered {status}"), str::to_owned));
        }
        response
            .json()
            .await
            .map_err(|err| format!("{package} answered something else: {err}"))
    }

    /// For a call the run gave up because it was stopped: tells its package, if it's a package's
    /// tool, that it's cancelled (see `brxsys-tool-api`), in the background. Only a real stop
    /// does this: a restart or a broken connection must leave what the call started running.
    pub fn give_up(&self, toolset: &Toolset, name: &str, input: &Value, caller: &Caller<'_>) {
        let Some(entry) = toolset.tools.iter().find(|entry| entry.name == name) else {
            return;
        };
        let Source::Package(package) = &entry.source else {
            return;
        };
        let call = ToolCall {
            input: entry.package_input(input),
            session: caller.session.to_string(),
            user: Some(caller.user),
        };
        let (tools, package, tool) = (self.clone(), package.clone(), entry.definition.name.clone());
        tokio::spawn(async move { tools.cancel(&package, &tool, &call).await });
    }

    async fn cancel(&self, package: &str, name: &str, call: &ToolCall) {
        let Ok((url, token)) = self.api.system() else {
            return;
        };
        let response = self
            .api
            .http
            .post(format!("{url}/pkg/{package}{TOOLS_PATH}/{name}/{CANCEL}"))
            .timeout(CANCEL_TIMEOUT)
            .bearer_auth(token)
            .json(call)
            .send()
            .await;
        match response.map(|response| response.status()) {
            Ok(status) if status.is_success() => {}
            // It has nothing to cancel.
            Ok(StatusCode::NOT_FOUND) => {}
            Ok(status) => tracing::info!(package, tool = name, %status, "a cancel was refused"),
            Err(err) => tracing::info!(package, tool = name, %err, "couldn't cancel a call"),
        }
    }
}

impl Entry {
    /// The call's input as its tool takes it: without the approval field the agent added.
    fn package_input(&self, input: &Value) -> Value {
        let mut input = input.clone();
        if self.asks
            && let Some(fields) = input.as_object_mut()
        {
            fields.remove(APPROVAL_FIELD);
        }
        input
    }
}

impl Toolset {
    /// The agent's own tools under `<prefix>_<name>`, then each package's under
    /// `<package>_<name>`; the first of two with the same name wins.
    fn new(
        own: Vec<(Own, Vec<ToolDefinition>)>,
        packages: Vec<(String, Vec<ToolDefinition>)>,
    ) -> Self {
        let mut names = HashSet::new();
        let mut tools = Vec::new();
        let sources = own
            .into_iter()
            .map(|(own, list)| (Source::Own(own), list))
            .chain(packages.into_iter().map(|(package, list)| (Source::Package(package), list)));
        for (source, definitions) in sources {
            let prefix = match &source {
                Source::Own(own) => own.prefix().to_owned(),
                Source::Package(package) => package.clone(),
            };
            for definition in definitions {
                let name = exposed_name(&prefix, &definition.name);
                if definition.name.is_empty() || !names.insert(name.clone()) {
                    tracing::warn!(prefix, tool = definition.name, "skipping a tool");
                    continue;
                }
                let asks = !definition.requires_approval
                    && definition.input_schema["properties"].get(APPROVAL_FIELD).is_none();
                tools.push(Entry {
                    name,
                    source: source.clone(),
                    definition,
                    asks,
                });
            }
        }
        tools.sort_by(|a, b| a.name.cmp(&b.name));
        Self {
            tools,
            skills: Vec::new(),
        }
    }

    /// The packages' skills, as the model knows them: `<package>/<name>`.
    pub fn package_skills(&self) -> Vec<Skill> {
        self.skills
            .iter()
            .map(|(package, skill)| Skill {
                name: format!("{package}/{}", skill.name),
                description: skill.description.trim().to_owned(),
                pinned: skill.pinned,
            })
            .collect()
    }

    fn package_skill(&self, package: &str, name: &str) -> Option<&SkillSummary> {
        self.skills
            .iter()
            .find(|(owner, skill)| owner == package && skill.name == name)
            .map(|(_, skill)| skill)
    }

    /// For the provider.
    pub fn definitions(&self) -> Vec<Tool> {
        self.tools
            .iter()
            .map(|entry| {
                let mut input_schema = entry.definition.input_schema.clone();
                if entry.asks {
                    add_approval_field(&mut input_schema);
                }
                Tool {
                    name: entry.name.clone(),
                    description: entry.definition.description.clone(),
                    input_schema,
                }
            })
            .collect()
    }

    /// Whether a tool only reads, so that calling it can't change anything.
    pub fn only_reads(&self, name: &str) -> bool {
        let Some(entry) = self.tools.iter().find(|entry| entry.name == name) else {
            return false;
        };
        let (reads, from) = match &entry.source {
            Source::Own(own) => (&OWN_READS[..], own.prefix()),
            Source::Package(package) => {
                (&PACKAGE_READS[..], package.strip_prefix(DEV).unwrap_or(package))
            }
        };
        reads.iter().any(|(source, names)| {
            *source == from && names.contains(&entry.definition.name.as_str())
        })
    }

    /// Why there's no tool of that name. A subagent's model knows of the one for UIs from skills.
    fn missing(&self, name: &str) -> String {
        let shows_uis = |entry: &Entry| matches!(entry.source, Source::Own(Own::Uis));
        if name == exposed_name(uis::NAME, uis::CREATE) && !self.tools.iter().any(shows_uis) {
            return NO_UIS.into();
        }
        format!("there's no tool called {name}")
    }

    /// Whether subagents don't have the tool (see [`Kit::Subagent`]).
    pub fn only_for_sessions(&self, name: &str) -> bool {
        self.tools.iter().any(|entry| {
            entry.name == name && matches!(entry.source, Source::Own(Own::Agents | Own::Uis))
        })
    }

    /// Whether a call waits for the user's approval: when its tool always does, or the model
    /// asked for it. `Some` with the model's reason (empty when it gave none).
    pub fn approval(&self, name: &str, input: &Value) -> Option<String> {
        let entry = self.tools.iter().find(|entry| entry.name == name)?;
        let reason = input[APPROVAL_FIELD].as_str().map(str::trim).unwrap_or_default();
        let asked = entry.asks && !reason.is_empty();
        (entry.definition.requires_approval || asked).then(|| reason.to_owned())
    }
}

/// Adds the approval field to an object schema's properties.
fn add_approval_field(schema: &mut Value) {
    let Some(schema) = schema.as_object_mut() else {
        return;
    };
    let properties = schema
        .entry("properties")
        .or_insert_with(|| Value::Object(Default::default()));
    if let Some(properties) = properties.as_object_mut() {
        properties.insert(
            APPROVAL_FIELD.into(),
            json!({ "type": "string", "description": APPROVAL_DESCRIPTION }),
        );
    }
}

/// `<package>_<name>`, in what models take as a tool's name: letters, digits, `_` and `-`, at most
/// 64 characters.
fn exposed_name(package: &str, name: &str) -> String {
    format!("{package}_{name}")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(MAX_NAME_LEN)
        .collect()
}

/// A tool's answer as a tool result's content: its text, cut to size, then its images, in order,
/// kept in the file store (see `images.rs`). At most [`images::MAX_IMAGES`] of them; the rest, and
/// those that aren't images the model can take, are left out with a note after the text.
pub async fn result_content(api: &SystemApi, output: &ToolOutput) -> Vec<Block> {
    let mut text = output_text(output);
    let given: Vec<_> = output
        .content
        .iter()
        .filter_map(|content| match content {
            Content::Image { mime_type, data } => Some((mime_type, data)),
            _ => None,
        })
        .collect();
    let mut notes = Vec::new();
    let mut stored = Vec::new();
    for (index, (mime_type, data)) in given.iter().enumerate().take(images::MAX_IMAGES) {
        match images::store(api, mime_type, data).await {
            Ok(image) => stored.push(Block::Image(image)),
            Err(err) => notes.push(format!("[image {} left out: {err}]", index + 1)),
        }
    }
    if let Some(extra) = given.len().checked_sub(images::MAX_IMAGES).filter(|n| *n > 0) {
        notes.push(format!(
            "[{extra} more image(s) left out: a tool result has at most {}]",
            images::MAX_IMAGES
        ));
    }
    if !notes.is_empty() {
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        text.push_str(&notes.join("\n"));
    }
    if text.is_empty() && stored.is_empty() {
        text = if output.is_error { "failed" } else { "done" }.into();
    }
    let text = (!text.is_empty()).then(|| Block::text(text));
    text.into_iter().chain(stored).collect()
}

/// The answer of a tool without images (as `skill_view`) as a tool result's content: its text, cut
/// to size.
pub fn text_content(output: &ToolOutput) -> Vec<ContentBlock> {
    let mut text = output_text(output);
    if text.is_empty() {
        text = if output.is_error { "failed" } else { "done" }.into();
    }
    vec![ContentBlock::Text { text }]
}

/// A tool's text, joined and cut to size.
fn output_text(output: &ToolOutput) -> String {
    let mut text: String = output
        .content
        .iter()
        .filter_map(|content| match content {
            Content::Text { text } => Some(text.as_str()),
            Content::Image { .. } | Content::Unknown => None,
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    if text.len() > MAX_OUTPUT_BYTES {
        let cut = text.floor_char_boundary(MAX_OUTPUT_BYTES);
        text.truncate(cut);
        text.push_str("\n\n[cut: the output was too long]");
    }
    text
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::images::{MAX_EDGE, MAX_IMAGES, StoredImage, tests::{fake_system, png_data}};

    fn tool(name: &str) -> ToolDefinition {
        ToolDefinition {
            name: name.into(),
            description: String::new(),
            input_schema: json!({"type": "object"}),
            requires_approval: false,
        }
    }

    #[test]
    fn names_tools_by_package() {
        let toolset = Toolset::new(
            vec![(Own::Shared, vec![tool("list")])],
            vec![
                ("dev_environment".into(), vec![tool("shell"), tool("read.file"), tool("")]),
                ("environment".into(), vec![tool("shell")]),
                ("dev".into(), vec![tool("environment_shell")]),
                // The agent's own come first.
                ("shared".into(), vec![tool("list")]),
            ],
        );
        let names: Vec<_> = toolset.definitions().into_iter().map(|t| t.name).collect();
        assert_eq!(
            names,
            [
                "dev_environment_read_file",
                "dev_environment_shell",
                "environment_shell",
                "shared_list"
            ]
        );
        assert!(matches!(toolset.tools[3].source, Source::Own(Own::Shared)));
        assert_eq!(toolset.tools.len(), 4);
        assert_eq!(exposed_name(&"p".repeat(70), "x").len(), MAX_NAME_LEN);
    }

    #[test]
    fn knows_what_only_reads() {
        let toolset = Toolset::new(
            vec![
                (Own::Shared, shared::definitions()),
                (Own::Skills, skills::definitions()),
                (Own::Sessions, transcripts::definitions()),
                (Own::Brx, brx::definitions()),
                (Own::Files, files::definitions()),
                (Own::Work, folds::read::definitions()),
                (Own::Uis, uis::definitions()),
                (Own::Agents, agents::definitions(&[], false)),
            ],
            vec![
                ("environment".into(), ["list", "read_file", "shell", "write_file"].map(tool).into()),
                ("dev_wiki".into(), vec![tool("search")]),
                // Not what the agent's own of that name does.
                ("files".into(), vec![tool("read_file")]),
                ("other".into(), vec![tool("search"), tool("list")]),
            ],
        );
        let all = toolset.definitions();
        let reads: Vec<_> =
            all.iter().map(|t| t.name.as_str()).filter(|name| toolset.only_reads(name)).collect();
        assert_eq!(
            reads,
            [
                "dev_wiki_search",
                "environment_list",
                "environment_read_file",
                "files_view",
                "sessions_read",
                "shared_list",
                "shared_read_file",
                "shared_search",
                "skill_search",
                "skill_view",
                "work_read",
            ]
        );
        assert!(!toolset.only_reads("no_such_tool"));
    }

    #[test]
    fn asks_for_approval() {
        let mut always = tool("delete");
        always.requires_approval = true;
        let mut own = tool("own");
        own.input_schema = json!({"type": "object", "properties": {"approval": {"type": "boolean"}}});
        let toolset = Toolset::new(vec![], vec![("p".into(), vec![tool("shell"), always, own])]);
        let schemas: HashMap<_, _> = toolset
            .definitions()
            .into_iter()
            .map(|tool| (tool.name, tool.input_schema))
            .collect();
        assert_eq!(schemas["p_shell"]["properties"]["approval"]["type"], "string");
        assert!(schemas["p_delete"].get("properties").is_none());
        assert_eq!(schemas["p_own"]["properties"]["approval"]["type"], "boolean");

        let risky = json!({"command": "rm -rf /", "approval": " Deletes everything "});
        assert_eq!(toolset.approval("p_shell", &risky).as_deref(), Some("Deletes everything"));
        assert_eq!(toolset.approval("p_shell", &json!({"approval": " "})), None);
        assert_eq!(toolset.approval("p_shell", &json!({"command": "ls"})), None);
        assert_eq!(toolset.approval("p_delete", &json!({})).as_deref(), Some(""));
        assert_eq!(toolset.approval("p_own", &json!({"approval": "yes"})), None);
        assert_eq!(toolset.approval("p_missing", &risky), None);
    }

    #[tokio::test]
    async fn cuts_long_output() {
        // Text only: no system needed.
        let api = SystemApi::at("http://127.0.0.1:9", "t");
        let output = ToolOutput::text("é".repeat(MAX_OUTPUT_BYTES));
        let content = result_content(&api, &output).await;
        let [Block::Content(ContentBlock::Text { text })] = content.as_slice() else {
            panic!()
        };
        assert!(text.len() < MAX_OUTPUT_BYTES + 100 && text.ends_with("too long]"));
        let empty = ToolOutput {
            content: vec![],
            is_error: true,
        };
        assert_eq!(result_content(&api, &empty).await, [Block::text("failed")]);
        assert_eq!(text_content(&empty), [ContentBlock::Text { text: "failed".into() }]);
        // As it was stored before images.
        let stored = serde_json::to_value(result_content(&api, &ToolOutput::text("ok")).await);
        assert_eq!(stored.unwrap(), json!([{"type": "text", "text": "ok"}]));
    }

    fn image(block: &Block) -> &StoredImage {
        match block {
            Block::Image(image) => image,
            other => panic!("not an image: {other:?}"),
        }
    }

    #[tokio::test]
    async fn keeps_text_then_images() {
        let (api, store) = fake_system().await;
        let output = ToolOutput {
            content: vec![
                Content::Text { text: "first".into() },
                Content::image("image/png", png_data(4000, 2000, false)),
                Content::Unknown,
                Content::Text { text: "second".into() },
                Content::image("image/png", png_data(20, 10, false)),
            ],
            is_error: false,
        };
        let content = result_content(&api, &output).await;
        assert_eq!(content.len(), 3);
        assert_eq!(content[0], Block::text("first\n\nsecond"));
        let (big, small) = (image(&content[1]), image(&content[2]));
        assert_eq!((big.width, big.height), (MAX_EDGE, MAX_EDGE / 2));
        assert_eq!((small.width, small.height), (20, 10));
        assert_ne!(big.file_id, small.file_id);
        assert_eq!(store.lock().unwrap().len(), 2);

        // Only images: no text block.
        let only = ToolOutput {
            content: vec![Content::image("image/png", png_data(2, 2, false))],
            is_error: false,
        };
        let content = result_content(&api, &only).await;
        assert!(matches!(content.as_slice(), [Block::Image(_)]));
    }

    #[tokio::test]
    async fn leaves_out_bad_and_extra_images_with_a_note() {
        let (api, store) = fake_system().await;
        let mut content = vec![
            Content::image("image/png", "%%%"),
            Content::image("image/bmp", "Qk0="),
        ];
        content.extend(
            (0..MAX_IMAGES + 2).map(|_| Content::image("image/png", png_data(3, 3, false))),
        );
        let output = ToolOutput {
            content,
            is_error: false,
        };
        let content = result_content(&api, &output).await;
        let Block::Content(ContentBlock::Text { text }) = &content[0] else {
            panic!("{content:?}")
        };
        assert_eq!(
            text,
            "[image 1 left out: its data isn't valid base64]\n\
             [image 2 left out: its type \"image/bmp\" isn't PNG, JPEG, GIF or WebP]\n\
             [4 more image(s) left out: a tool result has at most 5]"
        );
        // The first five: two bad, three stored.
        assert_eq!(content.len(), 4);
        assert_eq!(store.lock().unwrap().len(), 3);
    }

    #[tokio::test]
    async fn notes_an_image_the_store_refuses() {
        // Nothing listens there.
        let api = SystemApi::at("http://127.0.0.1:9", "t");
        let output = ToolOutput {
            content: vec![
                Content::Text { text: "shot".into() },
                Content::image("image/png", png_data(2, 2, false)),
            ],
            is_error: false,
        };
        let content = result_content(&api, &output).await;
        let [Block::Content(ContentBlock::Text { text })] = content.as_slice() else {
            panic!("{content:?}")
        };
        assert!(text.starts_with("shot\n\n[image 1 left out: it couldn't be stored"), "{text}");
    }
}
