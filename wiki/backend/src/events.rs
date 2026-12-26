//! Live updates: which page changed, sent to every open wiki page once the change is committed.
//! What changed is in the page's versions, or its comments; nothing is kept here.

use std::{convert::Infallible, time::Duration};

use axum::{
    Router,
    extract::State,
    response::sse::{self, KeepAlive, Sse},
    routing::get,
};
use futures_util::{Stream, stream};
use serde::Serialize;
use tokio::sync::broadcast::{self, error::RecvError};

use crate::{AppState, user::Reader};

/// The kind of a change of a page's comments, not of the page.
pub const COMMENT: &str = "comment";

#[derive(Serialize, Debug, Clone)]
pub struct Event {
    pub page_id: i64,
    /// The version's kind, e.g. `edit`, or [`COMMENT`].
    pub kind: &'static str,
    /// The page's version after it. A comment doesn't change it.
    pub version: i64,
    pub by: String,
}

#[derive(Clone)]
pub struct Events(broadcast::Sender<Event>);

impl Events {
    pub fn new() -> Self {
        Self(broadcast::channel(512).0)
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.0.subscribe()
    }

    pub fn publish(&self, event: Event) {
        tracing::debug!(?event, "changed");
        // No receivers is fine: nobody's watching.
        let _ = self.0.send(event);
    }
}

pub fn router() -> Router<AppState> {
    Router::new().route("/events/stream", get(stream_events))
}

/// Every change as it happens, as server-sent events: `event` with the event as JSON, and `resync`
/// when this watcher fell behind and missed some (reload then). Each connection starts with
/// `ready`, so a page loads after it and misses nothing in between.
async fn stream_events(
    _: Reader,
    State(state): State<AppState>,
) -> Sse<impl Stream<Item = Result<sse::Event, Infallible>>> {
    let events = stream::unfold(state.events.subscribe(), |mut events| async move {
        let message = match events.recv().await {
            Ok(event) => sse::Event::default()
                .event("event")
                .json_data(&event)
                .unwrap_or_else(|_| sse::Event::default().event("resync").data("")),
            Err(RecvError::Lagged(_)) => sse::Event::default().event("resync").data(""),
            Err(RecvError::Closed) => return None,
        };
        Some((Ok(message), events))
    });
    let ready = stream::once(async { Ok(sse::Event::default().event("ready").data("")) });
    Sse::new(stream::StreamExt::chain(ready, events))
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(20)))
}
