//! Files on tasks: images pasted into a description or comment, and documents. The bytes are in
//! the data dir under attachments/<id>; Markdown links to them as `api/attachments/<id>`.
//!
//! Uploads are streamed to a temp file in that dir and renamed into place when complete, so a
//! file of up to [`MAX_SIZE`] never sits in memory. Downloads stream too, whole or a single byte
//! range, so the file viewer (which passes `Range` through) can seek in a video.
//!
//! Reading one needs a signed-in user like everything else (or a package acting for one, such as
//! the file viewer), so the page fetches them with its token.

use std::{
    io,
    path::{Path as FsPath, PathBuf},
    time::{Duration, UNIX_EPOCH},
};

use axum::{
    Json, Router,
    body::Body,
    extract::{
        Path, Query, State,
        rejection::{PathRejection, QueryRejection},
    },
    http::{
        HeaderMap, HeaderName, HeaderValue, Method, StatusCode,
        header::{
            ACCEPT_RANGES, CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE,
            CONTENT_SECURITY_POLICY, CONTENT_TYPE, ETAG, IF_RANGE, LAST_MODIFIED, RANGE, VARY,
            X_CONTENT_TYPE_OPTIONS,
        },
    },
    response::{AppendHeaders, IntoResponse, Response},
    routing::{get, post},
};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{FromRow, SqliteConnection};
use tempfile::NamedTempFile;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio_util::io::ReaderStream;

use crate::{
    AppState,
    error::{ApiError, line},
    events::{Change, NewEvent},
    tasks,
    user::User,
};

/// The largest file a task takes.
pub const MAX_SIZE: u64 = 200 * 1024 * 1024;
/// Uploads in progress are written to temp files with this prefix in the attachments dir, and
/// renamed to their id when complete.
const TEMP_PREFIX: &str = ".upload-";
/// An upload whose client sends nothing for this long is dropped, with its temp file.
const IDLE_TIMEOUT: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 60 });
/// The read buffer of a download's stream; larger than `ReaderStream`'s default 4 KiB, for big
/// files.
const READ_BUFFER: usize = 64 * 1024;

#[derive(Serialize, FromRow, Debug, Clone)]
pub struct Attachment {
    pub id: i64,
    pub task_id: i64,
    pub filename: String,
    pub content_type: String,
    pub size: i64,
    pub uploaded_by: String,
    pub created_at: String,
}

pub fn router() -> Router<AppState> {
    Router::new()
        // The body is read as a stream with its own limit, so axum's default limit doesn't apply.
        .route("/tasks/{id}/attachments", post(upload))
        .route(
            "/attachments/{id}",
            get(download).head(download).delete(remove),
        )
}

pub async fn of_task(
    conn: &mut SqliteConnection,
    task_id: i64,
) -> Result<Vec<Attachment>, ApiError> {
    Ok(
        sqlx::query_as("SELECT * FROM attachments WHERE task_id = ? ORDER BY id")
            .bind(task_id)
            .fetch_all(conn)
            .await?,
    )
}

pub async fn of_board(conn: &mut SqliteConnection, board_id: i64) -> Result<Vec<i64>, ApiError> {
    Ok(sqlx::query_scalar(
        "SELECT a.id FROM attachments a JOIN tasks t ON t.id = a.task_id WHERE t.board_id = ?",
    )
    .bind(board_id)
    .fetch_all(conn)
    .await?)
}

fn dir(data_dir: &FsPath) -> PathBuf {
    data_dir.join("attachments")
}

fn path(state: &AppState, id: i64) -> PathBuf {
    dir(&state.files).join(id.to_string())
}

/// Removes the temp files of uploads a restart interrupted. Run at start, before serving.
pub async fn remove_unfinished_uploads(data_dir: &FsPath) -> io::Result<()> {
    let mut entries = match tokio::fs::read_dir(dir(data_dir)).await {
        Ok(entries) => entries,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    while let Some(entry) = entries.next_entry().await? {
        if !entry.file_name().to_string_lossy().starts_with(TEMP_PREFIX) {
            continue;
        }
        if let Err(err) = tokio::fs::remove_file(entry.path()).await {
            tracing::warn!(%err, path = %entry.path().display(), "couldn't remove an old upload");
        }
    }
    Ok(())
}

/// Removes deleted attachments' files. Their rows are already gone; a file that can't be removed
/// is only logged.
pub async fn remove_files(state: &AppState, ids: &[i64]) {
    for &id in ids {
        if let Err(err) = tokio::fs::remove_file(path(state, id)).await
            && err.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(id, %err, "couldn't remove an attachment's file");
        }
    }
}

#[derive(Deserialize)]
struct UploadQuery {
    filename: String,
}

/// Stores the request body as a file of the task, typed by its Content-Type. The body is
/// streamed to a temp file, counted against [`MAX_SIZE`] (`413` over it).
async fn upload(
    user: User,
    State(state): State<AppState>,
    task_id: Result<Path<i64>, PathRejection>,
    query: Result<Query<UploadQuery>, QueryRejection>,
    headers: HeaderMap,
    body: Body,
) -> Result<(StatusCode, Json<Attachment>), ApiError> {
    // As JSON errors like the rest of this API, not axum's plain-text ones.
    let Path(task_id) = task_id.map_err(|_| ApiError::NotFound)?;
    let Query(query) = query
        .map_err(|_| ApiError::BadRequest("the file name (`?filename=`) is missing".into()))?;
    // Only the name: no directories from the uploader's machine.
    let filename = query
        .filename
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default();
    let filename = line("file name", filename, 200)?;
    let content_type = headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(|value| {
            value
                .split(';')
                .next()
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase()
        })
        .filter(|value| {
            value.split_once('/').is_some_and(|(kind, sub)| {
                !kind.is_empty()
                    && !sub.is_empty()
                    && value
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "/.+-_".contains(c))
            })
        })
        .unwrap_or_else(|| "application/octet-stream".into());
    // Refused early when the client says it's too large; the stream is counted anyway.
    let declared = headers
        .get(CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());
    if declared.is_some_and(|size| size > MAX_SIZE) {
        return Err(too_large());
    }
    // Before taking the bytes: a missing task isn't worth 200 MB.
    tasks::find(&mut *state.db.acquire().await?, task_id).await?;

    // Dropping the temp file removes it, so an upload that fails anywhere before the rename
    // leaves nothing behind.
    let dir = dir(&state.files);
    tokio::fs::create_dir_all(&dir).await?;
    let temp = tempfile::Builder::new()
        .prefix(TEMP_PREFIX)
        .tempfile_in(&dir)?;
    let mut file = tokio::fs::File::from_std(temp.reopen()?);
    let mut size: u64 = 0;
    let mut stream = body.into_data_stream();
    loop {
        let next = tokio::time::timeout(IDLE_TIMEOUT, stream.next())
            .await
            .map_err(|_| ApiError::BadRequest("upload stalled".into()))?;
        let Some(chunk) = next else { break };
        let chunk = chunk.map_err(|err| ApiError::BadRequest(format!("upload failed: {err}")))?;
        size += chunk.len() as u64;
        if size > MAX_SIZE {
            return Err(too_large());
        }
        file.write_all(&chunk).await?;
    }
    if size == 0 {
        return Err(ApiError::BadRequest("the file is empty".into()));
    }
    file.sync_all().await?;
    drop(file);

    let upload = Upload {
        task_id,
        filename,
        content_type,
        size: size as i64,
    };
    // In a task of its own, so a client that goes away can't stop it between the rename and the
    // commit, which would leave a file without a row.
    let attachment = tokio::spawn(store(state, user, temp, upload))
        .await
        .map_err(ApiError::internal)??;
    Ok((StatusCode::CREATED, Json(attachment)))
}

struct Upload {
    task_id: i64,
    filename: String,
    content_type: String,
    size: i64,
}

/// Records the complete upload and moves its temp file to the new id.
async fn store(
    state: AppState,
    user: User,
    temp: NamedTempFile,
    upload: Upload,
) -> Result<Attachment, ApiError> {
    let Upload {
        task_id,
        filename,
        content_type,
        size,
    } = upload;
    let mut change = Change::begin(&state, &user).await?;
    // The write first, only if the task is still there: a transaction that reads first can't take
    // the write lock while another upload holds it (SQLite gives up at once instead of waiting
    // out the busy timeout), so parallel uploads would fail with "database is locked".
    let attachment: Attachment = sqlx::query_as(
        "INSERT INTO attachments (task_id, filename, content_type, size, uploaded_by)
         SELECT id, ?, ?, ?, ? FROM tasks WHERE id = ? RETURNING *",
    )
    .bind(&filename)
    .bind(&content_type)
    .bind(size)
    .bind(change.actor.clone())
    .bind(task_id)
    .fetch_optional(change.conn())
    .await?
    .ok_or(ApiError::NotFound)?;
    let task = tasks::find(change.conn(), task_id).await?;
    change
        .record(NewEvent {
            board_id: Some(task.board_id),
            task_id: Some(task_id),
            kind: "attachment.created",
            summary: format!("attached “{filename}” to #{task_id} “{}”", task.title),
            data: json!({ "attachment_id": attachment.id, "filename": filename }),
        })
        .await?;
    // The file first, then the row: a file without a row is only clutter, a row without its file
    // is a broken link.
    let file = path(&state, attachment.id);
    let target = file.clone();
    tokio::task::spawn_blocking(move || temp.persist(target))
        .await
        .map_err(ApiError::internal)?
        .map_err(|err| ApiError::internal(err.error))?;
    if let Err(err) = change.commit(&state).await {
        let _ = tokio::fs::remove_file(&file).await;
        return Err(err);
    }
    Ok(attachment)
}

fn too_large() -> ApiError {
    ApiError::TooLarge(format!(
        "files can be at most {} MB",
        MAX_SIZE / 1024 / 1024
    ))
}

/// Images that are safe to show inline; everything else downloads.
const INLINE: &[&str] = &[
    "image/png",
    "image/jpeg",
    "image/gif",
    "image/webp",
    "image/avif",
];

/// The file, or with a single `Range` the part of it it asks for (`206`). `HEAD` answers the
/// same headers without the body, and ignores `Range` like any method but `GET` (RFC 9110).
/// The same rules as the system's file store.
async fn download(
    _: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    method: Method,
    request_headers: HeaderMap,
) -> Result<Response, ApiError> {
    let attachment: Attachment = sqlx::query_as("SELECT * FROM attachments WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await?
        .ok_or(ApiError::NotFound)?;
    let mut file = match tokio::fs::File::open(path(&state, id)).await {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Err(ApiError::NotFound),
        Err(err) => return Err(err.into()),
    };
    let metadata = file.metadata().await?;
    let size = metadata.len();
    // From the stored file: its size and modification time, which change only if the bytes do.
    let modified = metadata.modified()?;
    let since_epoch = modified.duration_since(UNIX_EPOCH).unwrap_or_default();
    let etag = format!("\"{size:x}-{:x}\"", since_epoch.as_nanos());
    let last_modified = httpdate::fmt_http_date(modified);

    let inline = INLINE.contains(&attachment.content_type.as_str());
    let encoded: String = attachment
        .filename
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-' | b'_' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect();
    let disposition = format!(
        "{}; filename*=UTF-8''{encoded}",
        if inline { "inline" } else { "attachment" }
    );
    let value = |text: &str| {
        HeaderValue::from_str(text)
            .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream"))
    };
    // On every answer, 206 and 416 included.
    let mut headers: Vec<(HeaderName, HeaderValue)> = vec![
        (ACCEPT_RANGES, HeaderValue::from_static("bytes")),
        (ETAG, value(&etag)),
        (LAST_MODIFIED, value(&last_modified)),
        (CONTENT_DISPOSITION, value(&disposition)),
        (X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
        // Opened directly, a file can't run anything in the system's origin.
        (
            CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("default-src 'none'; img-src 'self'; sandbox"),
        ),
        // A file never changes: a new upload is a new id.
        (
            CACHE_CONTROL,
            HeaderValue::from_static("private, max-age=31536000, immutable"),
        ),
        // The cache is keyed on the URL alone otherwise: a browser would answer a later request
        // without a token from it.
        (VARY, HeaderValue::from_static("Authorization")),
    ];

    let range = if method == Method::GET && if_range_holds(&request_headers, &etag, &last_modified)
    {
        request_headers
            .get(RANGE)
            .and_then(|value| value.to_str().ok())
            .map(|value| parse_range(value, size))
    } else {
        None
    };
    let (status, start, len) = match range {
        Some(RangeAnswer::Unsatisfiable) => {
            headers.push((CONTENT_RANGE, value(&format!("bytes */{size}"))));
            headers.push((CONTENT_LENGTH, HeaderValue::from(0u64)));
            let status = StatusCode::RANGE_NOT_SATISFIABLE;
            return Ok((status, AppendHeaders(headers), Body::empty()).into_response());
        }
        Some(RangeAnswer::Part { start, end }) => {
            headers.push((CONTENT_RANGE, value(&format!("bytes {start}-{end}/{size}"))));
            (StatusCode::PARTIAL_CONTENT, start, end - start + 1)
        }
        Some(RangeAnswer::Whole) | None => (StatusCode::OK, 0, size),
    };
    headers.push((CONTENT_TYPE, value(&attachment.content_type)));
    headers.push((CONTENT_LENGTH, HeaderValue::from(len)));

    if method == Method::HEAD {
        return Ok((status, AppendHeaders(headers), Body::empty()).into_response());
    }
    if start > 0 {
        file.seek(io::SeekFrom::Start(start)).await?;
    }
    let body = Body::from_stream(ReaderStream::with_capacity(file.take(len), READ_BUFFER));
    Ok((status, AppendHeaders(headers), body).into_response())
}

/// Whether a `Range` may be used: there's no `If-Range`, or it names the current ETag or
/// `Last-Modified` exactly. Otherwise the file may have changed, and it's sent whole.
fn if_range_holds(headers: &HeaderMap, etag: &str, last_modified: &str) -> bool {
    match headers.get(IF_RANGE) {
        None => true,
        Some(value) => value
            .to_str()
            .is_ok_and(|value| value.trim() == etag || value.trim() == last_modified),
    }
}

#[derive(Debug, PartialEq)]
enum RangeAnswer {
    /// Bytes `start..=end`, within the file.
    Part { start: u64, end: u64 },
    /// None of it is in the file: `416`.
    Unsatisfiable,
    /// Several ranges, or a header we don't understand: the whole file, as RFC 9110 allows.
    Whole,
}

/// A `Range` header (`bytes=a-b`, `bytes=a-` or `bytes=-n`) against a file of `size` bytes.
fn parse_range(header: &str, size: u64) -> RangeAnswer {
    let Some((unit, spec)) = header.trim().split_once('=') else {
        return RangeAnswer::Whole;
    };
    if !unit.trim().eq_ignore_ascii_case("bytes") || spec.contains(',') {
        return RangeAnswer::Whole;
    }
    let Some((first, last)) = spec.trim().split_once('-') else {
        return RangeAnswer::Whole;
    };
    let number = |text: &str| -> Option<u64> {
        if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        // Too big for a u64 is past the end of any file.
        Some(text.parse().unwrap_or(u64::MAX))
    };
    let (first, last) = (first.trim(), last.trim());
    if first.is_empty() {
        // The last `n` bytes.
        let Some(suffix) = number(last) else {
            return RangeAnswer::Whole;
        };
        if suffix == 0 {
            return RangeAnswer::Unsatisfiable;
        }
        if size == 0 {
            // Nothing to send a part of; the empty file is the answer.
            return RangeAnswer::Whole;
        }
        return RangeAnswer::Part {
            start: size.saturating_sub(suffix),
            end: size - 1,
        };
    }
    let Some(start) = number(first) else {
        return RangeAnswer::Whole;
    };
    let end = if last.is_empty() {
        u64::MAX
    } else {
        match number(last) {
            Some(end) if end >= start => end,
            _ => return RangeAnswer::Whole,
        }
    };
    if start >= size {
        return RangeAnswer::Unsatisfiable;
    }
    RangeAnswer::Part {
        start,
        end: Ord::min(end, size - 1),
    }
}

async fn remove(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let mut change = Change::begin(&state, &user).await?;
    let attachment: Attachment = sqlx::query_as("SELECT * FROM attachments WHERE id = ?")
        .bind(id)
        .fetch_optional(change.conn())
        .await?
        .ok_or(ApiError::NotFound)?;
    let task = tasks::find(change.conn(), attachment.task_id).await?;
    sqlx::query("DELETE FROM attachments WHERE id = ?")
        .bind(id)
        .execute(change.conn())
        .await?;
    change
        .record(NewEvent {
            board_id: Some(task.board_id),
            task_id: Some(task.id),
            kind: "attachment.deleted",
            summary: format!(
                "removed “{}” from #{} “{}”",
                attachment.filename, task.id, task.title
            ),
            data: json!({ "attachment_id": id, "filename": attachment.filename }),
        })
        .await?;
    change.commit(&state).await?;
    remove_files(&state, &[id]).await;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_are_read_like_the_file_store() {
        use RangeAnswer::*;
        assert_eq!(parse_range("bytes=0-9", 100), Part { start: 0, end: 9 });
        assert_eq!(parse_range("bytes=90-", 100), Part { start: 90, end: 99 });
        assert_eq!(
            parse_range("bytes=90-500", 100),
            Part { start: 90, end: 99 }
        );
        assert_eq!(parse_range("bytes=-10", 100), Part { start: 90, end: 99 });
        assert_eq!(parse_range("bytes=-500", 100), Part { start: 0, end: 99 });
        assert_eq!(parse_range("bytes=100-", 100), Unsatisfiable);
        assert_eq!(
            parse_range("bytes=99999999999999999999999-", 100),
            Unsatisfiable
        );
        assert_eq!(
            parse_range("bytes=10-99999999999999999999999", 100),
            Part { start: 10, end: 99 }
        );
        assert_eq!(
            parse_range("bytes=-99999999999999999999999", 100),
            Part { start: 0, end: 99 }
        );
        assert_eq!(parse_range("bytes=-0", 100), Unsatisfiable);
        assert_eq!(parse_range("bytes=0-1,5-6", 100), Whole);
        assert_eq!(parse_range("bytes=5-1", 100), Whole);
        assert_eq!(parse_range("items=0-1", 100), Whole);
        assert_eq!(parse_range("bytes=x-1", 100), Whole);
        assert_eq!(parse_range("bytes=+1-2", 100), Whole);
        assert_eq!(parse_range("bytes=-5", 0), Whole);
    }

    #[tokio::test]
    async fn unfinished_uploads_are_removed_at_start() {
        let temp = tempfile::tempdir().unwrap();
        // No attachments dir yet: nothing to do.
        remove_unfinished_uploads(temp.path()).await.unwrap();
        let dir = dir(temp.path());
        tokio::fs::create_dir_all(&dir).await.unwrap();
        tokio::fs::write(dir.join(".upload-old"), b"x")
            .await
            .unwrap();
        tokio::fs::write(dir.join("7"), b"kept").await.unwrap();
        remove_unfinished_uploads(temp.path()).await.unwrap();
        assert!(!dir.join(".upload-old").exists());
        assert!(dir.join("7").exists());
    }
}
