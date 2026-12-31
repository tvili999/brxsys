use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post, put},
};
use serde_json::{Value, json};

use super::{
    Idp,
    failures::Failure,
    people::PEOPLE,
    settings::{CLIENT_ID, CLIENT_SECRET},
};

pub fn router() -> Router<Arc<Idp>> {
    Router::new()
        .route("/mock/state", get(state))
        .route(
            "/mock/failures/{failure}",
            put(switch_on).delete(switch_off),
        )
        .route("/mock/reset", post(reset))
}

async fn state(State(idp): State<Arc<Idp>>) -> Json<Value> {
    let failures = idp.failures.lock().unwrap().clone();
    let is_on = |failure| json!({ "name": failure, "on": failures.contains(&failure) });
    Json(json!({
        "settings": {
            "issuer": idp.settings.issuer(),
            "client_id": CLIENT_ID,
            "client_secret": CLIENT_SECRET,
            "return_addresses": idp.settings.return_addresses,
        },
        "people": PEOPLE,
        "failures": Failure::ALL.map(is_on),
        "requests": idp.arrivals.lock().unwrap().newest_first(),
    }))
}

async fn switch_on(State(idp): State<Arc<Idp>>, Path(failure): Path<Failure>) -> StatusCode {
    idp.failures.lock().unwrap().insert(failure);
    StatusCode::NO_CONTENT
}

async fn switch_off(State(idp): State<Arc<Idp>>, Path(failure): Path<Failure>) -> StatusCode {
    idp.failures.lock().unwrap().remove(&failure);
    StatusCode::NO_CONTENT
}

async fn reset(State(idp): State<Arc<Idp>>) -> StatusCode {
    idp.failures.lock().unwrap().clear();
    idp.arrivals.lock().unwrap().forget();
    StatusCode::NO_CONTENT
}
