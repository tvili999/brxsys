//! Pushing a new version to a merge request, which moves the comments along or makes them outdated.

use std::collections::{BTreeMap, BTreeSet};

use chrono::Utc;
use serde::Deserialize;

use crate::{
    diff::{Content, File, Kind, between},
    discussions::{self, Discussion},
    error::{ApiError, ApiResult},
    model::{DiffRefs, Gitlab, MergeRequest, Version},
    pipelines::{Pipeline, Status},
    repository::Signature,
};

/// What the new version changes. When nothing is asked, it puts a line at the top of a file, so
/// that the comments in it move.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Push {
    /// The files' new texts by their paths, or `null` for a deleted one.
    files: BTreeMap<String, Option<String>>,
    /// Lines of the newest version that become different, so that comments on them are outdated.
    change_lines: Vec<ChangeLine>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChangeLine {
    path: String,
    /// The line's number in the new file, or for a removed line, which comes back, in the old one.
    new_line: Option<u32>,
    old_line: Option<u32>,
}

/// Gives the new version's id.
pub fn push(gitlab: &mut Gitlab, at: usize, push: &Push) -> ApiResult<u64> {
    let merge_request = &gitlab.merge_requests[at];
    let project = gitlab.project(merge_request.project);
    if !project
        .repository
        .branches
        .contains_key(&merge_request.source_branch)
    {
        return Err(ApiError::invalid("the source branch was deleted"));
    }
    let files = next_files(merge_request, push)?;
    let author = merge_request.author;
    let changes = between(&merge_request.latest().files, &files);
    let (project, branch) = (project.id, merge_request.source_branch.clone());
    let refs = merge_request.latest().refs.clone();
    let title = format!("Push version {}", merge_request.versions.len() + 1);
    let signature = Signature::by(gitlab.user(author).person(), Utc::now());
    let head = gitlab
        .repository_mut(project)
        .commit_to(&branch, &title, signature, changes);
    let next = Next {
        by: author,
        added: format!(
            "added 1 commit\n\n<ul><li>{} - {title}</li></ul>",
            &head[..8]
        ),
        refs: DiffRefs { head, ..refs },
        files,
    };
    gitlab.merge_requests[at].merge_error = None;
    Ok(add_version(gitlab, at, next))
}

pub struct Next {
    pub by: u64,
    pub refs: DiffRefs,
    pub files: Vec<File>,
    pub added: String,
}

pub fn add_version(gitlab: &mut Gitlab, at: usize, next: Next) -> u64 {
    let Next {
        by,
        refs,
        files,
        added,
    } = next;
    let merge_request = &gitlab.merge_requests[at];
    let number = merge_request.versions.len() + 1;
    let version = Version {
        id: merge_request.id * 100 + number as u64,
        refs,
        created_at: Utc::now(),
        files,
        pipeline: merge_request.latest().pipeline.map(|_| Pipeline {
            status: Status::Running,
            since: Utc::now(),
        }),
    };
    let version_id = version.id;
    let link = format!(
        "/{}/-/merge_requests/{}/diffs?diff_id={version_id}",
        gitlab.project(merge_request.project).path,
        merge_request.iid,
    );

    let newest = merge_request.latest();
    let mut moved = Vec::new();
    let mut outdated = Vec::new();
    for (index, discussion) in merge_request.discussions.iter().enumerate() {
        let position = discussion.notes[0].position.as_ref();
        let Some(position) = position.filter(|position| position.refs == newest.refs) else {
            continue;
        };
        match position.follow(newest, &version) {
            Some(position) => moved.push((index, position)),
            None => outdated.push((index, position.clone())),
        }
    }
    for (index, position) in moved {
        for note in &mut gitlab.merge_requests[at].discussions[index].notes {
            note.position = Some(position.clone());
        }
    }
    for (index, position) in outdated {
        let body = format!("changed this line in [version {number} of the diff]({link})");
        let mut note = gitlab.new_note(discussions::Kind::System, by, &body, Utc::now());
        note.position = Some(position);
        gitlab.merge_requests[at].discussions[index]
            .notes
            .push(note);
    }

    let body = format!("{added}\n\n[Compare with previous version]({link})");
    let note = gitlab.new_note(discussions::Kind::System, by, &body, Utc::now());
    let merge_request = &mut gitlab.merge_requests[at];
    merge_request.discussions.push(Discussion::new(note));
    merge_request.versions.push(version);
    merge_request.updated_at = Utc::now();
    gitlab.try_merging(at);
    version_id
}

fn next_files(merge_request: &MergeRequest, push: &Push) -> ApiResult<Vec<File>> {
    let mut files = merge_request.latest().files.clone();
    for (path, text) in &push.files {
        match files.iter_mut().find(|file| file.new_path == *path) {
            Some(file) => *file = file.with_new(text.clone()),
            None => files.push(File::new(path, None, text.as_deref())),
        }
    }
    let changed: BTreeSet<&String> = push.change_lines.iter().map(|line| &line.path).collect();
    for path in changed {
        let file = files.iter_mut().find(|file| file.new_path == *path);
        let file = file.ok_or_else(|| ApiError::invalid(&format!("{path} isn't in the diff")))?;
        *file = change_lines(file, &push.change_lines)?;
    }
    if push.files.is_empty() && push.change_lines.is_empty() {
        let line = format!("Pushed as version {}\n", merge_request.versions.len() + 1);
        let mut texts = files
            .iter_mut()
            .filter(|file| file.content == Content::Text);
        match texts.find(|file| file.new.is_some()) {
            Some(file) => {
                let text = line + file.new.as_deref().unwrap_or_default();
                *file = file.with_new(Some(text));
            }
            None => files.push(File::new("PUSHED.md", None, Some(&line))),
        }
    }
    // What's the same again isn't a change any more.
    files.retain(|file| file.old != file.new || file.old_path != file.new_path);
    Ok(files)
}

/// Changes all the asked lines of the file at once, because their numbers are those from before.
fn change_lines(file: &File, changes: &[ChangeLine]) -> ApiResult<File> {
    let changes: Vec<&ChangeLine> = changes
        .iter()
        .filter(|change| change.path == file.new_path)
        .collect();
    let mut text = String::new();
    let mut found = 0;
    for line in &file.lines {
        let changed = changes.iter().any(|change| match line.kind {
            Kind::Removed => change.new_line.is_none() && change.old_line == line.old_line(),
            _ => change.new_line == line.new_line(),
        });
        found += usize::from(changed);
        match (line.kind, changed) {
            (Kind::Removed, false) => {}
            (Kind::Removed, true) | (_, false) => text += &line.text,
            (_, true) => {
                let content = line.text.trim_end_matches('\n');
                text += &format!("{content} (changed){}", &line.text[content.len()..]);
            }
        }
    }
    if found < changes.len() {
        let error = format!("change_lines has a line that isn't in {}", file.new_path);
        return Err(ApiError::invalid(&error));
    }
    Ok(file.with_new((!text.is_empty()).then_some(text)))
}
