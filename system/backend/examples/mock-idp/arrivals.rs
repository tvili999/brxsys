use std::{
    collections::VecDeque,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use axum::{
    body::{Body, Bytes, to_bytes},
    extract::{Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Serialize;

use crate::Idp;

const KEPT_ARRIVALS: usize = 200;
const MAX_BODY_BYTES: usize = 64 * 1024;

#[derive(Clone, Serialize)]
pub struct Arrival {
    id: u64,
    at_milliseconds: u64,
    method: String,
    address: String,
    client: Option<String>,
    body: String,
    status: Option<u16>,
    problem: Option<String>,
}

#[derive(Default)]
pub struct Arrivals {
    oldest_first: VecDeque<Arrival>,
    last_id: u64,
}

impl Arrivals {
    pub fn newest_first(&self) -> Vec<Arrival> {
        self.oldest_first.iter().rev().cloned().collect()
    }

    pub fn forget(&mut self) {
        self.oldest_first.clear();
    }

    fn add(&mut self, arrival: Arrival) -> u64 {
        self.last_id += 1;
        if self.oldest_first.len() == KEPT_ARRIVALS {
            self.oldest_first.pop_front();
        }
        self.oldest_first.push_back(Arrival {
            id: self.last_id,
            ..arrival
        });
        self.last_id
    }

    fn answered(&mut self, id: u64, status: StatusCode, problem: Option<String>) {
        if let Some(arrival) = self.oldest_first.iter_mut().find(|it| it.id == id) {
            arrival.status = Some(status.as_u16());
            arrival.problem = problem;
        }
    }
}

pub async fn record(State(idp): State<Arc<Idp>>, request: Request, next: Next) -> Response {
    let (parts, body) = request.into_parts();
    let Ok(body) = to_bytes(body, MAX_BODY_BYTES).await else {
        return StatusCode::PAYLOAD_TOO_LARGE.into_response();
    };
    let id = idp.arrivals.lock().unwrap().add(Arrival {
        id: 0,
        at_milliseconds: now_in_milliseconds(),
        method: parts.method.to_string(),
        address: parts.uri.to_string(),
        client: client_of(&parts.headers),
        body: text_of(&body),
        status: None,
        problem: None,
    });
    let answer = next.run(Request::from_parts(parts, body.into())).await;
    let (parts, body) = answer.into_parts();
    let body = to_bytes(body, usize::MAX).await.unwrap_or_default();
    let failed = parts.status.is_client_error() || parts.status.is_server_error();
    let problem = failed.then(|| text_of(&body));
    idp.arrivals
        .lock()
        .unwrap()
        .answered(id, parts.status, problem);
    Response::from_parts(parts, Body::from(body))
}

fn now_in_milliseconds() -> u64 {
    let since_1970 = SystemTime::now().duration_since(UNIX_EPOCH);
    since_1970.unwrap_or_default().as_millis() as u64
}

fn text_of(body: &Bytes) -> String {
    String::from_utf8_lossy(body).into_owned()
}

fn client_of(headers: &HeaderMap) -> Option<String> {
    let encoded = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let sent = STANDARD.decode(encoded.strip_prefix("Basic ")?).ok()?;
    let sent = String::from_utf8(sent).ok()?;
    sent.split(':').next().map(str::to_owned)
}
