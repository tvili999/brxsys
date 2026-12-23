//! The vault's UIs for the agent's chat (the UI part of `brxsys-tool-api`), each in a module of its
//! own: `show` and `request`. The list isn't secret: anyone may read it.

use axum::{Json, Router, routing::get};
use brxsys_tool_api::{UI_PATH, UiDefinition};

use crate::{AppState, request, show};

/// The paths the agent calls.
pub fn router() -> Router<AppState> {
    Router::new()
        .route(UI_PATH, get(list))
        .merge(show::router())
        .merge(request::router())
}

async fn list() -> Json<Vec<UiDefinition>> {
    Json(vec![show::definition(), request::definition()])
}
