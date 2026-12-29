use serde_json::{Value, json};

use crate::{
    model::{Project, time},
    repository::Commit,
};

fn commit_json(commit: &Commit, project: &Project, url: &str) -> Value {
    let signature = &commit.signature;
    json!({
        "id": commit.id,
        "short_id": commit.id[..8],
        "created_at": time(signature.committed_at),
        "parent_ids": commit.parents,
        "title": title(&commit.message),
        "message": commit.message,
        "author_name": signature.author.name,
        "author_email": signature.author.email,
        "authored_date": time(signature.authored_at),
        "committer_name": signature.committer.name,
        "committer_email": signature.committer.email,
        "committed_date": time(signature.committed_at),
        "trailers": {},
        "extended_trailers": {},
        "web_url": format!("{url}/{}/-/commit/{}", project.path, commit.id),
    })
}

pub fn merge_request_commit_json(commit: &Commit, project: &Project, url: &str) -> Value {
    let mut body = commit_json(commit, project, url);
    body["parent_ids"] = json!([]);
    body
}

fn title(message: &str) -> &str {
    if message.trim().is_empty() {
        return "No commit message";
    }
    message.split(['\r', '\n']).next().unwrap_or_default()
}
