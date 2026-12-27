//! The recording of a user's voice, by which a speech-to-text provider that can (see `stt.rs`) listens
//! to them alone. It's the only audio that's ever kept: a file of its own in the data dir, so that
//! deleting it leaves nothing of it in the database. It goes to the chosen speech-to-text provider while
//! the user is listened to, and nowhere else, and is never logged.

use std::{io, os::unix::fs::OpenOptionsExt, path::PathBuf, time::SystemTime};

use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, State, rejection::BytesRejection},
    http::{
        StatusCode,
        header::{CACHE_CONTROL, CONTENT_TYPE},
    },
    response::IntoResponse,
    routing::get,
};
use brxsys_stt_provider_api::{MAX_VOICE_SECONDS, MIN_VOICE_SECONDS, SAMPLE_RATE};
use serde::Serialize;
use sqlx::SqlitePool;
use tokio::{io::AsyncWriteExt, sync::Mutex};

use crate::{AppState, error::ApiError, user::User};

const BYTES_PER_SECOND: usize = 2 * SAMPLE_RATE as usize;
const MAX_BYTES: usize = MAX_VOICE_SECONDS as usize * BYTES_PER_SECOND;
/// A recording quieter than this has no voice in it; 1 is the loudest there is.
const MIN_LEVEL: f64 = 0.002;

/// One is written or deleted at a time, so none comes back after it was deleted.
static CHANGING: Mutex<()> = Mutex::const_new(());

/// Which recording it is: another one once it's replaced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Version(SystemTime, u64);

/// In the data dir, beside the database.
fn path(db: &SqlitePool, User(user): User) -> PathBuf {
    let options = db.connect_options();
    let dir = options.get_filename().parent().map(ToOwned::to_owned).unwrap_or_default();
    dir.join("voices").join(format!("{user}.pcm"))
}

fn found<T>(result: io::Result<T>) -> Result<Option<T>, ApiError> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(ApiError::internal(err)),
    }
}

/// The user's voice, as 16-bit samples like those that are listened to; `None` without a recording.
pub async fn load(db: &SqlitePool, user: User) -> Result<Option<Vec<u8>>, ApiError> {
    found(tokio::fs::read(path(db, user)).await)
}

pub async fn version(db: &SqlitePool, user: User) -> Result<Option<Version>, ApiError> {
    let Some(meta) = found(tokio::fs::metadata(path(db, user)).await)? else {
        return Ok(None);
    };
    Ok(Some(Version(meta.modified().map_err(ApiError::internal)?, meta.len())))
}

pub fn router() -> Router<AppState> {
    Router::new().route(
        "/voice/own",
        // A little more is read, for an error that says why.
        get(play).put(keep).delete(remove).layer(DefaultBodyLimit::max(2 * MAX_BYTES)),
    )
}

#[derive(Serialize)]
struct Kept {
    seconds: f32,
}

/// Keeps a recording, in place of the one before: samples as they're listened to.
async fn keep(
    user: User,
    State(state): State<AppState>,
    audio: Result<Bytes, BytesRejection>,
) -> Result<Json<Kept>, ApiError> {
    let wrong_length = || {
        ApiError::BadRequest(format!(
            "the recording must be {MIN_VOICE_SECONDS} to {MAX_VOICE_SECONDS} seconds long"
        ))
    };
    let audio = audio.map_err(|_| wrong_length())?;
    let (samples, []) = audio.as_chunks::<2>() else {
        return Err(ApiError::BadRequest("the recording must be whole 16-bit samples".into()));
    };
    if audio.len() < MIN_VOICE_SECONDS as usize * BYTES_PER_SECOND || audio.len() > MAX_BYTES {
        return Err(wrong_length());
    }
    let sum: f64 = samples.iter().map(|&s| f64::from(i16::from_le_bytes(s)).powi(2)).sum();
    if (sum / samples.len() as f64).sqrt() / 32_768.0 < MIN_LEVEL {
        return Err(ApiError::BadRequest("nothing can be heard in the recording".into()));
    }
    let _changing = CHANGING.lock().await;
    write(path(&state.db, user), &audio).await.map_err(ApiError::internal)?;
    Ok(Json(Kept { seconds: audio.len() as f32 / BYTES_PER_SECOND as f32 }))
}

/// Whole or not at all, and only for the agent to read.
async fn write(path: PathBuf, audio: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        tokio::fs::create_dir_all(dir).await?;
    }
    let partial = path.with_extension("new");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true).mode(0o600);
    let mut file = tokio::fs::OpenOptions::from(options).open(&partial).await?;
    file.write_all(audio).await?;
    file.sync_all().await?;
    tokio::fs::rename(partial, path).await
}

/// The recording as a WAV file, to hear it back.
async fn play(
    user: User,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, ApiError> {
    let audio = load(&state.db, user).await?.ok_or(ApiError::NotFound)?;
    let headers = [(CONTENT_TYPE, "audio/wav"), (CACHE_CONTROL, "no-store")];
    Ok((headers, wav(&audio)))
}

fn wav(audio: &[u8]) -> Vec<u8> {
    let length = audio.len() as u32;
    let mut file = Vec::with_capacity(44 + audio.len());
    file.extend(b"RIFF");
    file.extend((36 + length).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16u32.to_le_bytes());
    // Plain samples, in one channel.
    file.extend([1u16, 1].map(u16::to_le_bytes).concat());
    file.extend([SAMPLE_RATE, 2 * SAMPLE_RATE].map(u32::to_le_bytes).concat());
    file.extend([2u16, 16].map(u16::to_le_bytes).concat());
    file.extend(b"data");
    file.extend(length.to_le_bytes());
    file.extend(audio);
    file
}

async fn remove(
    user: User,
    State(state): State<AppState>,
) -> Result<StatusCode, ApiError> {
    let _changing = CHANGING.lock().await;
    let path = path(&state.db, user);
    // One that was cut off while it was written, too.
    found(tokio::fs::remove_file(path.with_extension("new")).await)?;
    found(tokio::fs::remove_file(path).await)?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests;
