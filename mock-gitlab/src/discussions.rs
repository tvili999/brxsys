//! The discussions of a merge request: reading them and commenting.

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    response::Response,
    routing::{get, post},
};
use chrono::Utc;
use serde_json::{Value, json};

use crate::{
    Shared,
    auth::Caller,
    error::{ApiError, ApiResult},
    merge_requests::{PATH, find},
    model::{Gitlab, MergeRequest, Time, sha, time},
    paging::Paging,
    params::Params,
};

const MAX_BODY: usize = 1_000_000;

pub struct Discussion {
    pub id: String,
    pub notes: Vec<Note>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// A comment outside of any thread.
    Comment,
    /// A part of a thread about the whole merge request.
    Thread,
    /// What GitLab wrote about something that happened.
    System,
}

pub struct Note {
    pub id: u64,
    pub kind: Kind,
    pub author: u64,
    pub body: String,
    pub created_at: Time,
    pub updated_at: Time,
    /// By whom and when.
    pub resolved: Option<(u64, Time)>,
}

impl Note {
    fn resolvable(&self) -> bool {
        self.kind == Kind::Thread
    }
}

impl Discussion {
    pub fn resolvable(&self) -> bool {
        self.notes.iter().any(Note::resolvable)
    }

    pub fn resolved(&self) -> bool {
        self.resolvable() && self.unresolved().next().is_none()
    }

    fn unresolved(&self) -> impl Iterator<Item = &Note> {
        self.notes
            .iter()
            .filter(|note| note.resolvable() && note.resolved.is_none())
    }
}

impl Gitlab {
    pub fn new_note(&mut self, kind: Kind, author: u64, body: &str, at: Time) -> Note {
        self.last_id += 1;
        Note {
            id: self.last_id,
            kind,
            author,
            body: body.to_owned(),
            created_at: at,
            updated_at: at,
            resolved: None,
        }
    }
}

impl Discussion {
    pub fn new(note: Note) -> Self {
        Self {
            id: sha(&format!("discussion {}", note.id)),
            notes: vec![note],
        }
    }
}

pub fn router() -> Router<Shared> {
    let one = format!("{PATH}/discussions/{{discussion}}");
    Router::new()
        .route(&format!("{PATH}/discussions"), get(discussions).post(start))
        .route(&one, get(discussion))
        .route(&format!("{one}/notes"), post(reply))
}

/// Oldest first.
async fn discussions(
    State(mock): State<Shared>,
    caller: Caller,
    Path((project, iid)): Path<(String, String)>,
    paging: Paging,
) -> ApiResult<Response> {
    let user = caller.reader()?;
    let gitlab = mock.gitlab();
    let merge_request = &gitlab.merge_requests[find(&gitlab, user, &project, &iid)?];
    Ok(paging.answer(&merge_request.discussions, |discussion| {
        discussion_json(&gitlab, merge_request, discussion, &mock.url.base)
    }))
}

async fn discussion(
    State(mock): State<Shared>,
    caller: Caller,
    Path((project, iid, id)): Path<(String, String, String)>,
) -> ApiResult<Json<Value>> {
    let user = caller.reader()?;
    let gitlab = mock.gitlab();
    let merge_request = &gitlab.merge_requests[find(&gitlab, user, &project, &iid)?];
    let discussion = &merge_request.discussions[find_discussion(merge_request, &id)?];
    Ok(Json(discussion_json(
        &gitlab,
        merge_request,
        discussion,
        &mock.url.base,
    )))
}

async fn start(
    State(mock): State<Shared>,
    caller: Caller,
    Path((project, iid)): Path<(String, String)>,
    params: Params,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let user = caller.writer()?;
    let mut gitlab = mock.gitlab();
    let at = find(&gitlab, Some(user), &project, &iid)?;
    let body = read_body(&params)?;
    let note = gitlab.new_note(Kind::Thread, user, &body, Utc::now());
    let discussion = Discussion::new(note);
    let merge_request = &gitlab.merge_requests[at];
    let answer = discussion_json(&gitlab, merge_request, &discussion, &mock.url.base);
    gitlab.merge_requests[at].discussions.push(discussion);
    gitlab.merge_requests[at].updated_at = Utc::now();
    Ok((StatusCode::CREATED, Json(answer)))
}

async fn reply(
    State(mock): State<Shared>,
    caller: Caller,
    Path((project, iid, id)): Path<(String, String, String)>,
    params: Params,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let user = caller.writer()?;
    let mut gitlab = mock.gitlab();
    let at = find(&gitlab, Some(user), &project, &iid)?;
    let in_discussion = find_discussion(&gitlab.merge_requests[at], &id)?;
    let body = read_body(&params)?;
    let mut note = gitlab.new_note(Kind::Thread, user, &body, Utc::now());
    let merge_request = &mut gitlab.merge_requests[at];
    let discussion = &mut merge_request.discussions[in_discussion];
    match discussion.notes[0].kind {
        Kind::System => return Err(ApiError::bad_request("Discussion is an individual note.")),
        // The first reply makes a thread of a comment.
        Kind::Comment => discussion.notes[0].kind = Kind::Thread,
        Kind::Thread => {}
    }
    // A reply doesn't open a resolved thread again.
    if discussion.resolved() {
        note.resolved = Some((user, Utc::now()));
    }
    discussion.notes.push(note);
    merge_request.updated_at = Utc::now();
    let merge_request = &gitlab.merge_requests[at];
    let note = merge_request.discussions[in_discussion].notes.last();
    let note = note.expect("it was just added");
    Ok((
        StatusCode::CREATED,
        Json(note_json(&gitlab, merge_request, note, &mock.url.base)),
    ))
}

fn find_discussion(merge_request: &MergeRequest, id: &str) -> ApiResult<usize> {
    let mut discussions = merge_request.discussions.iter();
    discussions
        .position(|discussion| discussion.id == id)
        .ok_or_else(|| ApiError::not_found("Discussion"))
}

fn read_body(params: &Params) -> ApiResult<String> {
    params.require(&["body"])?;
    let body = params.text("body")?.unwrap_or_default();
    if body.trim().is_empty() {
        return Err(ApiError::note("note", &["can't be blank"]));
    }
    if body.chars().count() > MAX_BODY {
        let error = format!("is too long (maximum is {MAX_BODY} characters)");
        return Err(ApiError::note("note", &[&error]));
    }
    Ok(body)
}

pub fn discussion_json(
    gitlab: &Gitlab,
    merge_request: &MergeRequest,
    discussion: &Discussion,
    url: &str,
) -> Value {
    let notes: Vec<Value> = discussion
        .notes
        .iter()
        .map(|note| note_json(gitlab, merge_request, note, url))
        .collect();
    json!({
        "id": discussion.id,
        "individual_note": matches!(discussion.notes[0].kind, Kind::Comment | Kind::System),
        "notes": notes,
    })
}

fn note_json(gitlab: &Gitlab, merge_request: &MergeRequest, note: &Note, url: &str) -> Value {
    let mut body = json!({
        "id": note.id,
        "type": match note.kind {
            Kind::Thread => Some("DiscussionNote"),
            Kind::Comment | Kind::System => None,
        },
        "body": note.body,
        "author": gitlab.user_json(note.author, url),
        "created_at": time(note.created_at),
        "updated_at": time(note.updated_at),
        "system": note.kind == Kind::System,
        "noteable_id": merge_request.id,
        "noteable_type": "MergeRequest",
        "noteable_iid": merge_request.iid,
        "project_id": merge_request.project,
        "resolvable": note.resolvable(),
        "confidential": false,
        "internal": false,
        "imported": false,
        "imported_from": "none",
        "commands_changes": {},
    });
    if note.resolvable() {
        let by = note.resolved.map(|(user, _)| gitlab.user_json(user, url));
        body["resolved"] = note.resolved.is_some().into();
        body["resolved_by"] = json!(by);
        body["resolved_at"] = json!(note.resolved.map(|(_, at)| time(at)));
    }
    body
}
