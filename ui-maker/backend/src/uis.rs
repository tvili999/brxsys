//! The package's UI `show` for the agent's chat (the UI part of `brxsys-tool-api`), and what its page
//! asks for: how far a UI is and its code, only for the user it was made for.

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post},
};
use brxsys_tool_api::{Display, UI_PATH, UiCheck, UiDefinition, UiPrepared};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{
    error::ApiError,
    maker::{Maker, Ui},
    request::Request,
    user::{Backend, User},
};

/// The paths the agent calls. The list isn't secret: anyone may read it.
pub fn router() -> Router<Maker> {
    Router::new()
        .route(UI_PATH, get(list))
        .route("/ai/v1/ui/show/check", post(check))
        .route("/ai/v1/ui/show/prepare", post(prepare))
}

/// The page's API, under `/api`.
pub fn api() -> Router<Maker> {
    Router::new()
        .route("/uis/{reference}", get(view))
        .route("/uis/{reference}/broken", post(broken))
        .route("/uis/{reference}/retry", post(retry))
}

async fn list() -> Json<Vec<UiDefinition>> {
    Json(vec![UiDefinition {
        name: "show".into(),
        description: "A UI made to order that shows something, such as a chart, a comparison or \
                      values to try out: describe it and give its data."
            .into(),
        params: json!({
            "type": "object",
            "properties": {
                "description": {
                    "type": "string",
                    "description": "What it's for, what's on it and what the user can do. Not the \
                                    data. At most 4000 characters.",
                },
                "input": {
                    "type": "object",
                    "description": "The data it shows, at most 15000 bytes as JSON.",
                },
            },
            "required": ["description", "input"],
            "additionalProperties": false,
        }),
        path: "/show".into(),
        display: vec![Display::Block],
        answers: false,
    }])
}

async fn check(Json(check): Json<UiCheck>) -> Result<StatusCode, ApiError> {
    Request::read(&check.params).map_err(ApiError::BadRequest)?;
    Ok(StatusCode::NO_CONTENT)
}

/// The agent makes a UI: starts writing it, so the user waits less.
async fn prepare(
    _: Backend,
    State(maker): State<Maker>,
    Json(check): Json<UiCheck>,
) -> Result<Json<UiPrepared>, ApiError> {
    let request = Request::read(&check.params).map_err(ApiError::BadRequest)?;
    let user = check
        .user
        .ok_or_else(|| ApiError::BadRequest("a UI is made for a user".into()))?;
    let reference = Some(maker.create(user, &request).await?);
    Ok(Json(UiPrepared { reference }))
}

/// A UI as its page gets it.
#[derive(Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum View {
    Making {
        /// How many bytes there are of it.
        written: usize,
        /// It broke, and is written again.
        fixing: bool,
    },
    Ready {
        /// Which code it is, to say which one broke.
        design: i64,
        html: String,
    },
    Failed {
        error: String,
    },
}

async fn owned(maker: &Maker, user: User, reference: &str) -> Result<Ui, ApiError> {
    let ui = maker.find(user.0, reference).await?;
    ui.ok_or(ApiError::NotFound)
}

async fn view(
    user: User,
    State(maker): State<Maker>,
    Path(reference): Path<String>,
) -> Result<Json<View>, ApiError> {
    let ui = owned(&maker, user, &reference).await?;
    Ok(Json(match (ui.state.as_str(), ui.design_id) {
        ("ready", Some(design)) => View::Ready {
            design,
            html: maker.html(design).await?,
        },
        ("making", _) => View::Making {
            written: maker.written(&ui),
            fixing: ui.fixes > 0,
        },
        _ => View::Failed {
            error: ui.error.unwrap_or_default(),
        },
    }))
}

#[derive(Deserialize)]
struct Report {
    design: i64,
    error: String,
}

async fn broken(
    user: User,
    State(maker): State<Maker>,
    Path(reference): Path<String>,
    Json(report): Json<Report>,
) -> Result<StatusCode, ApiError> {
    let ui = owned(&maker, user, &reference).await?;
    maker.broken(&ui, report.design, &report.error).await?;
    Ok(StatusCode::ACCEPTED)
}

async fn retry(
    user: User,
    State(maker): State<Maker>,
    Path(reference): Path<String>,
) -> Result<StatusCode, ApiError> {
    let ui = owned(&maker, user, &reference).await?;
    maker.retry(&ui).await?;
    Ok(StatusCode::ACCEPTED)
}
