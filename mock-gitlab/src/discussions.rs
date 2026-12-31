//! The discussions of a merge request: reading them, commenting and resolving.

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    response::Response,
    routing::{get, post, put},
};
use chrono::Utc;
use serde_json::{Value, json};

use crate::{
    Shared,
    auth::Caller,
    error::{ApiError, ApiResult},
    merge_requests::{PATH, find},
    model::{DEVELOPER, Gitlab, MAINTAINER, MergeRequest, Time, sha, time},
    paging::Paging,
    params::Params,
    positions::Position,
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
    /// A part of a thread about the whole merge request, or about a place in its changes.
    Thread,
    Diff,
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
    pub position: Option<Position>,
    /// By whom and when.
    pub resolved: Option<(u64, Time)>,
}

impl Note {
    fn resolvable(&self) -> bool {
        matches!(self.kind, Kind::Thread | Kind::Diff)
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

    pub fn set_resolved(&mut self, by: Option<u64>) {
        for note in self.notes.iter_mut().filter(|note| note.resolvable()) {
            note.resolved = by.map(|user| (user, Utc::now()));
        }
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
            position: None,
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
        .route(&one, get(discussion).put(resolve))
        .route(&format!("{one}/notes"), post(reply))
        .route(&format!("{one}/notes/{{note}}"), put(edit).delete(delete))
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

/// On the merge request, or on a place in its changes when there's a `position`.
async fn start(
    State(mock): State<Shared>,
    caller: Caller,
    Path((project, iid)): Path<(String, String)>,
    params: Params,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let user = caller.writer()?;
    let mut gitlab = mock.gitlab();
    let at = find_to_write(&gitlab, user, &project, &iid)?;
    let body = read_body(&params)?;
    let position = match params.inside("position")? {
        Some(position) => Some(Position::read(&position, &gitlab.merge_requests[at])?),
        None => None,
    };
    let kind = if position.is_some() {
        Kind::Diff
    } else {
        Kind::Thread
    };
    let mut note = gitlab.new_note(kind, user, &body, Utc::now());
    note.position = position;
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
    let at = find_to_write(&gitlab, user, &project, &iid)?;
    let in_discussion = find_discussion(&gitlab.merge_requests[at], &id)?;
    let body = read_body(&params)?;
    let mut note = gitlab.new_note(Kind::Thread, user, &body, Utc::now());
    let merge_request = &mut gitlab.merge_requests[at];
    let discussion = &mut merge_request.discussions[in_discussion];
    match discussion.notes[0].kind {
        Kind::System => return Err(ApiError::bad_request("Discussion is an individual note.")),
        // The first reply makes a thread of a comment.
        Kind::Comment => discussion.notes[0].kind = Kind::Thread,
        kind => note.kind = kind,
    }
    note.position = discussion.notes[0].position.clone();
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

async fn resolve(
    State(mock): State<Shared>,
    caller: Caller,
    Path((project, iid, id)): Path<(String, String, String)>,
    params: Params,
) -> ApiResult<Json<Value>> {
    let user = caller.writer()?;
    let mut gitlab = mock.gitlab();
    let at = find_to_write(&gitlab, user, &project, &iid)?;
    params.require(&["resolved"])?;
    let resolved = params.flag("resolved")? == Some(true);
    let in_discussion = find_discussion(&gitlab.merge_requests[at], &id)?;
    let may = may_resolve(&gitlab, &gitlab.merge_requests[at], user);
    let discussion = &mut gitlab.merge_requests[at].discussions[in_discussion];
    if !may || !discussion.resolvable() {
        return Err(ApiError::forbidden());
    }
    discussion.set_resolved(resolved.then_some(user));
    let merge_request = &gitlab.merge_requests[at];
    Ok(Json(discussion_json(
        &gitlab,
        merge_request,
        &merge_request.discussions[in_discussion],
        &mock.url.base,
    )))
}

/// Changes a note's text, or resolves only that one.
async fn edit(
    State(mock): State<Shared>,
    caller: Caller,
    Path((project, iid, id, note)): Path<(String, String, String, String)>,
    params: Params,
) -> ApiResult<Json<Value>> {
    let user = caller.writer()?;
    let mut gitlab = mock.gitlab();
    let at = find_to_write(&gitlab, user, &project, &iid)?;
    match (params.has("body"), params.has("resolved")) {
        (true, true) => {
            return Err(ApiError::invalid("body, resolved are mutually exclusive"));
        }
        (false, false) => {
            return Err(ApiError::invalid(
                "body, resolved are missing, exactly one parameter must be provided",
            ));
        }
        _ => {}
    }
    let (in_discussion, in_notes) = find_note(&gitlab.merge_requests[at], &id, &note)?;
    let merge_request = &gitlab.merge_requests[at];
    let note = &merge_request.discussions[in_discussion].notes[in_notes];
    let may_edit = may_edit(&gitlab, merge_request, note, user);
    let may_resolve = may_resolve(&gitlab, merge_request, user);
    let note = &mut gitlab.merge_requests[at].discussions[in_discussion].notes[in_notes];
    if let Some(resolved) = params.flag("resolved")? {
        if !may_resolve {
            return Err(ApiError::forbidden());
        }
        if !note.resolvable() {
            return Err(ApiError::bad_request("Note is not resolvable"));
        }
        note.resolved = resolved.then(|| (user, Utc::now()));
    } else {
        if !may_edit {
            return Err(ApiError::forbidden());
        }
        note.body = read_body(&params)?;
        note.updated_at = Utc::now();
    }
    let merge_request = &gitlab.merge_requests[at];
    let note = &merge_request.discussions[in_discussion].notes[in_notes];
    Ok(Json(note_json(
        &gitlab,
        merge_request,
        note,
        &mock.url.base,
    )))
}

/// Deletes a note, and with the last one its discussion.
async fn delete(
    State(mock): State<Shared>,
    caller: Caller,
    Path((project, iid, id, note)): Path<(String, String, String, String)>,
) -> ApiResult<StatusCode> {
    let user = caller.writer()?;
    let mut gitlab = mock.gitlab();
    let at = find_to_write(&gitlab, user, &project, &iid)?;
    let (in_discussion, in_notes) = find_note(&gitlab.merge_requests[at], &id, &note)?;
    let merge_request = &gitlab.merge_requests[at];
    let note = &merge_request.discussions[in_discussion].notes[in_notes];
    if !may_edit(&gitlab, merge_request, note, user) {
        return Err(ApiError::forbidden());
    }
    let discussions = &mut gitlab.merge_requests[at].discussions;
    let notes = &mut discussions[in_discussion].notes;
    notes.remove(in_notes);
    if notes.iter().all(|note| note.kind == Kind::System) {
        discussions.remove(in_discussion);
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Finds a merge request that the user may write in: when it's locked, only members may.
fn find_to_write(gitlab: &Gitlab, user: u64, project: &str, iid: &str) -> ApiResult<usize> {
    let at = find(gitlab, Some(user), project, iid)?;
    let merge_request = &gitlab.merge_requests[at];
    let member = gitlab.project(merge_request.project).level(Some(user)) > 0;
    if merge_request.locked && !member {
        return Err(ApiError::forbidden());
    }
    Ok(at)
}

fn find_discussion(merge_request: &MergeRequest, id: &str) -> ApiResult<usize> {
    let mut discussions = merge_request.discussions.iter();
    discussions
        .position(|discussion| discussion.id == id)
        .ok_or_else(|| ApiError::not_found("Discussion"))
}

fn find_note(merge_request: &MergeRequest, id: &str, note: &str) -> ApiResult<(usize, usize)> {
    let note: u64 = note
        .parse()
        .map_err(|_| ApiError::invalid("note_id is invalid"))?;
    let at = find_discussion(merge_request, id)?;
    let mut notes = merge_request.discussions[at].notes.iter();
    let note = notes
        .position(|it| it.id == note)
        .ok_or_else(|| ApiError::not_found("Note"))?;
    Ok((at, note))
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

/// Developers resolve, and whoever opened the merge request.
fn may_resolve(gitlab: &Gitlab, merge_request: &MergeRequest, user: u64) -> bool {
    let project = gitlab.project(merge_request.project);
    merge_request.author == user || project.level(Some(user)) >= DEVELOPER
}

/// One's own notes, and for maintainers everyone's.
fn may_edit(gitlab: &Gitlab, merge_request: &MergeRequest, note: &Note, user: u64) -> bool {
    let project = gitlab.project(merge_request.project);
    let maintainer = project.level(Some(user)) >= MAINTAINER;
    note.kind != Kind::System && (maintainer || note.author == user)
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
            Kind::Diff => Some("DiffNote"),
            // As the one that says that the discussion it's in is outdated.
            Kind::System if note.position.is_some() => Some("DiffNote"),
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
    if let Some(position) = &note.position {
        body["commit_id"] = Value::Null;
        body["position"] = json!(position);
    }
    if note.resolvable() {
        let by = note.resolved.map(|(user, _)| gitlab.user_json(user, url));
        body["resolved"] = note.resolved.is_some().into();
        body["resolved_by"] = json!(by);
        body["resolved_at"] = json!(note.resolved.map(|(_, at)| time(at)));
    }
    body
}
