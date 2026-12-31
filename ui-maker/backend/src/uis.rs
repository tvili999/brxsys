//! The package's UIs `show` and `ask` for the agent's chat (the UI part of `brxsys-tool-api`), and what its page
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
    level::Level,
    maker::{Design, Maker, Ui},
    request::{Kind, Request},
    user::{Backend, User},
};

/// The longest that what the user says is wrong may be, in characters.
const MAX_WRONG_CHARS: usize = 2_000;

/// Why there's no `ask` in an automation, for its model: what to do instead of waiting.
const NOBODY_ANSWERS: &str = "nobody is there to answer: an automation or a script started this reply, \
     not the user. Don't wait for an answer. Go on without it: decide yourself and say what you chose, \
     or, when only the user can decide, end with what you need from them, as your instructions say";

/// The paths the agent calls. The list isn't secret: anyone may read it.
pub fn router() -> Router<Maker> {
    Router::new()
        .route(UI_PATH, get(list))
        .route("/ai/v1/ui/{name}/check", post(check))
        .route("/ai/v1/ui/{name}/prepare", post(prepare))
}

/// The page's API, under `/api`.
pub fn api() -> Router<Maker> {
    Router::new()
        .route("/uis/{reference}", get(view))
        .route("/uis/{reference}/broken", post(broken))
        .route("/uis/{reference}/retry", post(retry))
        .route("/uis/{reference}/fix", post(fix))
        .route("/uis/{reference}/back", post(back))
        .route("/uis/{reference}/answered", post(answered))
}

async fn list() -> Json<Vec<UiDefinition>> {
    Json(Kind::ALL.map(definition).into())
}

fn definition(kind: Kind) -> UiDefinition {
    let mut params = json!({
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
            "level": {
                "type": "string",
                "enum": Level::ALL,
                "default": Level::default(),
                "description": "How capable a model writes it. `capable` takes longer and costs \
                                more: only for a complex UI, such as a visualization with \
                                several linked parts, a simulation or a drawing of its own kind.",
            },
        },
        "required": ["description", "input"],
        "additionalProperties": false,
    });
    let description = match kind {
        Kind::Show => {
            "A UI made to order that shows something, such as a chart, a comparison or values to try \
             out: describe it and give its data."
        }
        Kind::Ask => {
            params["properties"]["output"] = json!({
                "type": "object",
                "description": "JSON Schema of the answer: an object with `properties`. The answer \
                                fits it. Never ask for a secret.",
            });
            params["required"] = json!(["description", "input", "output"]);
            "A UI made to order that the user answers, such as several decisions on one form, or items \
             to pick and put in order: describe it, give its data and the shape of the answer."
        }
    };
    UiDefinition {
        name: kind.as_str().into(),
        description: description.into(),
        params,
        path: format!("/{}", kind.as_str()),
        display: vec![Display::Block],
        answers: kind == Kind::Ask,
    }
}

fn read(name: &str, check: &UiCheck) -> Result<Request, ApiError> {
    let kind = Kind::parse(name).ok_or(ApiError::NotFound)?;
    if kind == Kind::Ask && check.unattended {
        return Err(ApiError::Forbidden(NOBODY_ANSWERS));
    }
    Request::read(kind, &check.params).map_err(ApiError::BadRequest)
}

async fn check(Path(name): Path<String>, Json(check): Json<UiCheck>) -> Result<StatusCode, ApiError> {
    read(&name, &check)?;
    Ok(StatusCode::NO_CONTENT)
}

/// The agent makes a UI: starts writing it, so the user waits less.
async fn prepare(
    _: Backend,
    State(maker): State<Maker>,
    Path(name): Path<String>,
    Json(check): Json<UiCheck>,
) -> Result<Json<UiPrepared>, ApiError> {
    let request = read(&name, &check)?;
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
        /// The user can go back to the one before.
        can_go_back: bool,
        /// How many bytes there are of the fix the user asked for, while it's written.
        #[serde(skip_serializing_if = "Option::is_none")]
        fixing: Option<usize>,
        /// The user answered it, and that's kept here.
        answered: bool,
        /// Why the last fix failed.
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    Failed {
        error: String,
        /// The code that failed, if there's any: the user can have it fixed.
        #[serde(skip_serializing_if = "Option::is_none")]
        design: Option<i64>,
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
        ("ready", Some(design)) => {
            let Design { html, before_id } = maker.design(design).await?;
            View::Ready {
                design,
                html,
                can_go_back: before_id.is_some(),
                fixing: ui.fixing.then(|| maker.written(&ui)),
                answered: ui.answered,
                error: ui.error,
            }
        }
        ("making", _) => View::Making {
            written: maker.written(&ui),
            fixing: ui.fixes > 0,
        },
        _ if ui.fixing => View::Making {
            written: maker.written(&ui),
            fixing: true,
        },
        (_, design) => View::Failed {
            design,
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

#[derive(Deserialize)]
struct Complaint {
    design: i64,
    /// What the user says is wrong; may be empty.
    wrong: String,
    /// The errors the UI had while it was open.
    errors: Vec<String>,
}

async fn fix(
    user: User,
    State(maker): State<Maker>,
    Path(reference): Path<String>,
    Json(complaint): Json<Complaint>,
) -> Result<StatusCode, ApiError> {
    let Complaint { design, wrong, errors } = complaint;
    if wrong.chars().count() > MAX_WRONG_CHARS {
        return Err(ApiError::BadRequest(format!(
            "at most {MAX_WRONG_CHARS} characters are allowed"
        )));
    }
    let ui = owned(&maker, user, &reference).await?;
    maker.fix(&ui, design, &wrong, &errors).await?;
    Ok(StatusCode::ACCEPTED)
}

/// Which code the user went back from, or answered.
#[derive(Deserialize)]
struct Shown {
    design: i64,
}

async fn back(
    user: User,
    State(maker): State<Maker>,
    Path(reference): Path<String>,
    Json(shown): Json<Shown>,
) -> Result<StatusCode, ApiError> {
    let ui = owned(&maker, user, &reference).await?;
    maker.go_back(&ui, shown.design).await?;
    Ok(StatusCode::ACCEPTED)
}

/// The chat took the user's answer. The answer itself is only kept there.
async fn answered(
    user: User,
    State(maker): State<Maker>,
    Path(reference): Path<String>,
    Json(shown): Json<Shown>,
) -> Result<StatusCode, ApiError> {
    let ui = owned(&maker, user, &reference).await?;
    maker.answered(&ui, shown.design).await?;
    Ok(StatusCode::NO_CONTENT)
}
