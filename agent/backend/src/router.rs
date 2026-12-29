//! The model router: an auto model is a model of the routes provider (see `routes.rs`) with a
//! route for each [`Tier`], e.g. Opus for planning and a fast model for implementing. Sessions,
//! subagents and automations pick one like any model, and each of its requests goes to the route of
//! one tier.
//!
//! Which tier is the session's phase, kept with it (see [`Routing`]): a turn starts on
//! [`Tier::FIRST`], planning, and once a call of one of the [`EDITING_TOOLS`] succeeds in it, the
//! rest of the turn is implementing. The user may choose the tier of the next request instead (see
//! [`set_phase`]). Subagents and the quick jobs on the side of a session (compaction summaries,
//! skill searches) use [`Tier::SIDE`], and leave the phase as it is. A model that isn't an auto
//! model never goes through here.
//!
//! Auto models are kept with the routes, in the same table, so the two share ids and names. A
//! tier's route answers as it does on its own: when its entry's usage limit is reached, its runs
//! stop until a user continues it.

use std::collections::{BTreeMap, HashMap};

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, put},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::SqlitePool;

use crate::{
    AppState,
    error::ApiError,
    images::Block,
    routes::{self, ROUTES, Route, Routes},
    user::User,
};

/// The tools that edit files, by the names models call them (see `tools::exposed_name`): the
/// environment package's, which edit files in the VMs, the shared folder's and the skills'. Once a
/// call of one succeeds, the turn is past planning.
pub const EDITING_TOOLS: [&str; 6] = [
    "environment_write_file",
    "environment_edit_file",
    "shared_write_file",
    "shared_edit_file",
    "skill_write",
    "skill_edit",
];

/// What a request of an auto model is for, which picks its route.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    /// Understanding the task and deciding what to do: a strong model.
    Plan,
    /// Carrying out what was decided: a faster, cheaper model.
    Implement,
}

impl Tier {
    /// Every tier, in the order they're shown. An auto model has a route for each; a new tier
    /// needs a variant here, and a rule for when requests use it.
    pub const ALL: [Self; 2] = [Self::Plan, Self::Implement];
    /// Where each turn starts.
    pub const FIRST: Self = Self::Plan;
    /// The tier for the quick jobs on the side of a session (compaction summaries, skill searches)
    /// and for subagents: the cheap one.
    pub const SIDE: Self = Self::Implement;

    /// As it's stored and sent.
    pub fn name(self) -> &'static str {
        match self {
            Self::Plan => "plan",
            Self::Implement => "implement",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|tier| tier.name() == name)
    }
}

/// How a run on an auto model picks the tier of each of its requests, and keeps the session's
/// phase.
pub struct Routing {
    session: i64,
    asks: Asks,
}

/// Whose requests they are.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Asks {
    /// A session's own, which has a phase.
    Session,
    /// A subagent's: they all go to [`Tier::SIDE`], and it keeps no phase.
    Subagent,
    /// A side job's (see `runs/side_job.rs`): they all go to the tier its parent was at when it
    /// started, as that one's model has read the conversation.
    SideJob,
}

impl Routing {
    /// For a run of `session` (a subagent's when it has a `parent`, which may be a side job) on the
    /// provider's model; `None` unless that's an auto model.
    pub async fn of(
        routes: &Routes,
        provider: &str,
        model: &str,
        session: i64,
        parent: Option<i64>,
        side_job: bool,
    ) -> Option<Self> {
        if provider != ROUTES {
            return None;
        }
        routes.find_auto(model).await?;
        Some(Self {
            session,
            asks: match parent {
                Some(_) if side_job => Asks::SideJob,
                Some(_) => Asks::Subagent,
                None => Asks::Session,
            },
        })
    }

    /// The tier of the run's next request, which becomes the session's phase: the one the user
    /// chose for it, if they did, else [`Tier::FIRST`] for the first request of a turn
    /// (`new_turn`), else the phase as it is.
    pub async fn tier(&self, db: &SqlitePool, new_turn: bool) -> Tier {
        let phase: Result<Option<String>, _> = match self.asks {
            Asks::Subagent => return Tier::SIDE,
            Asks::SideJob => {
                sqlx::query_scalar("SELECT phase FROM sessions WHERE id = ?")
                    .bind(self.session)
                    .fetch_one(db)
                    .await
            }
            Asks::Session => {
                sqlx::query_scalar(
                    "UPDATE sessions
                     SET phase = COALESCE(next_phase, CASE WHEN ? THEN NULL ELSE phase END, ?),
                         next_phase = NULL
                     WHERE id = ? RETURNING phase",
                )
                .bind(new_turn)
                .bind(Tier::FIRST.name())
                .bind(self.session)
                .fetch_one(db)
                .await
            }
        };
        match phase {
            Ok(phase) => phase
                .as_deref()
                .and_then(Tier::parse)
                .unwrap_or(Tier::FIRST),
            Err(err) => {
                tracing::error!(
                    ?err,
                    session = self.session,
                    "couldn't keep the session's phase"
                );
                Tier::FIRST
            }
        }
    }

    /// Moves the session on to implementing when the round's calls edited a file (see
    /// [`edited`]): its next requests go to that tier, until the next turn.
    pub async fn after_calls(
        &self,
        db: &SqlitePool,
        calls: &[(String, String, Value)],
        results: &HashMap<String, (Vec<Block>, bool)>,
    ) {
        if self.asks != Asks::Session || !edited(calls, results) {
            return;
        }
        let set = sqlx::query("UPDATE sessions SET phase = ? WHERE id = ?")
            .bind(Tier::Implement.name())
            .bind(self.session)
            .execute(db)
            .await;
        if let Err(err) = set {
            tracing::error!(
                ?err,
                session = self.session,
                "couldn't keep the session's phase"
            );
        }
    }
}

/// Whether one of the calls (id, name, input) edited a file: one of the [`EDITING_TOOLS`] whose
/// result (by call id) isn't an error. A call that didn't run has none.
fn edited(
    calls: &[(String, String, Value)],
    results: &HashMap<String, (Vec<Block>, bool)>,
) -> bool {
    calls.iter().any(|(id, name, _)| {
        EDITING_TOOLS.contains(&name.as_str())
            && results.get(id).is_some_and(|(_, is_error)| !is_error)
    })
}

/// An auto model: a name, and the route of each tier.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct Auto {
    pub id: i64,
    pub name: String,
    /// The route of each tier, by id.
    pub tiers: BTreeMap<Tier, i64>,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    name: String,
    tiers: String,
}

impl Row {
    fn auto(self) -> Auto {
        Auto {
            id: self.id,
            name: self.name,
            tiers: serde_json::from_str(&self.tiers).unwrap_or_default(),
        }
    }
}

impl Routes {
    pub async fn autos(&self) -> Result<Vec<Auto>, sqlx::Error> {
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT id, name, tiers FROM routes WHERE tiers IS NOT NULL ORDER BY name",
        )
        .fetch_all(&self.db)
        .await?;
        Ok(rows.into_iter().map(Row::auto).collect())
    }

    /// The auto model a model id of the routes provider names.
    pub async fn find_auto(&self, model: &str) -> Option<Auto> {
        let id: i64 = model.parse().ok()?;
        let row: Option<Row> =
            sqlx::query_as("SELECT id, name, tiers FROM routes WHERE id = ? AND tiers IS NOT NULL")
                .bind(id)
                .fetch_optional(&self.db)
                .await
                .inspect_err(|err| tracing::warn!(?err, "couldn't read an auto model"))
                .ok()?;
        row.map(Row::auto)
    }

    /// The route of the auto model's tier.
    pub async fn tier_route(&self, auto: &Auto, tier: Tier) -> Result<Route, String> {
        let gone = || {
            format!(
                "the route of the auto model “{}” for the {} tier doesn't exist any more",
                auto.name,
                tier.name()
            )
        };
        let id = auto.tiers.get(&tier).ok_or_else(gone)?;
        self.find(&id.to_string()).await.ok_or_else(gone)
    }

    /// The names of the auto models that use the route.
    pub async fn used_by(&self, route: i64) -> Result<Vec<String>, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT name FROM routes WHERE tiers IS NOT NULL
             AND EXISTS (SELECT 1 FROM json_each(routes.tiers) WHERE json_each.value = ?)
             ORDER BY name",
        )
        .bind(route)
        .fetch_all(&self.db)
        .await
    }
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/auto-models", get(list).post(create))
        .route("/auto-models/{id}", put(update).delete(remove))
        .route("/sessions/{id}/phase", put(set_phase))
}

#[derive(Deserialize)]
struct Body {
    name: String,
    /// The route of each tier, by id.
    tiers: BTreeMap<Tier, i64>,
}

/// A name as a route's, and an existing route (not an auto model) for each tier.
async fn validate(routes: &Routes, body: Body) -> Result<(String, String), ApiError> {
    let name = body.name.trim().to_owned();
    let tiers: Vec<&str> = Tier::ALL.iter().map(|tier| tier.name()).collect();
    if !routes::valid_name(&name) || Tier::ALL.iter().any(|tier| !body.tiers.contains_key(tier)) {
        return Err(ApiError::BadRequest(format!(
            "an auto model needs a name of up to {} characters and a route for each tier ({})",
            routes::MAX_NAME_CHARS,
            tiers.join(", ")
        )));
    }
    for (tier, id) in &body.tiers {
        if routes.find(&id.to_string()).await.is_none() {
            return Err(ApiError::BadRequest(format!(
                "the {} tier's route doesn't exist (an auto model's tiers are routes, not auto \
                 models)",
                tier.name()
            )));
        }
    }
    let tiers = serde_json::to_string(&body.tiers).map_err(ApiError::internal)?;
    Ok((name, tiers))
}

async fn list(_user: User, State(state): State<AppState>) -> Result<Json<Vec<Auto>>, ApiError> {
    Ok(Json(state.providers.routes().autos().await?))
}

async fn create(
    _user: User,
    State(state): State<AppState>,
    Json(body): Json<Body>,
) -> Result<(StatusCode, Json<Auto>), ApiError> {
    let routes = state.providers.routes();
    let (name, tiers) = validate(routes, body).await?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO routes (name, entries, tiers) VALUES (?, '[]', ?) RETURNING id",
    )
    .bind(name)
    .bind(tiers)
    .fetch_one(&routes.db)
    .await
    .map_err(routes::name_taken)?;
    let auto = routes
        .find_auto(&id.to_string())
        .await
        .ok_or(ApiError::NotFound)?;
    Ok((StatusCode::CREATED, Json(auto)))
}

async fn update(
    _user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<Body>,
) -> Result<Json<Auto>, ApiError> {
    let routes = state.providers.routes();
    let (name, tiers) = validate(routes, body).await?;
    let done =
        sqlx::query("UPDATE routes SET name = ?, tiers = ? WHERE id = ? AND tiers IS NOT NULL")
            .bind(name)
            .bind(tiers)
            .bind(id)
            .execute(&routes.db)
            .await
            .map_err(routes::name_taken)?;
    if done.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    let auto = routes
        .find_auto(&id.to_string())
        .await
        .ok_or(ApiError::NotFound)?;
    Ok(Json(auto))
}

async fn remove(
    _user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let done = sqlx::query("DELETE FROM routes WHERE id = ? AND tiers IS NOT NULL")
        .bind(id)
        .execute(&state.providers.routes().db)
        .await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct NextPhase {
    /// `null` takes the choice back.
    next: Option<Tier>,
}

/// Chooses the tier of the session's next request, for an auto model: it goes first, and the
/// session's phase stays there (see [`Routing::tier`]). The user's own call only.
async fn set_phase(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<NextPhase>,
) -> Result<StatusCode, ApiError> {
    let done = sqlx::query("UPDATE sessions SET next_phase = ? WHERE id = ? AND user_id = ?")
        .bind(body.next.map(Tier::name))
        .bind(id)
        .bind(user.0)
        .execute(&state.db)
        .await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use brxsys_provider_api::MessagesRequest;
    use futures_util::StreamExt;
    use serde_json::{Value, json};

    use super::*;
    use crate::{automations::tests::Agent, routes::ROUTES};

    /// Two routes of the fake provider, one for each tier, and an auto model of them; their ids.
    pub(crate) async fn auto_model(agent: &Agent) -> (i64, i64, i64) {
        let mut ids = Vec::new();
        for (name, model) in [("Big", "fake-1"), ("Small", "fake-2")] {
            let route =
                json!({ "name": name, "entries": [{ "provider": "fake", "model": model }] });
            let (code, made) = agent.call("POST", "/routes", Some(1), Some(route)).await;
            assert_eq!(code, StatusCode::CREATED, "{made}");
            ids.push(made["id"].as_i64().unwrap());
        }
        let body = json!({ "name": "Auto", "tiers": { "plan": ids[0], "implement": ids[1] } });
        let (code, made) = agent
            .call("POST", "/auto-models", Some(1), Some(body))
            .await;
        assert_eq!(code, StatusCode::CREATED, "{made}");
        (made["id"].as_i64().unwrap(), ids[0], ids[1])
    }

    #[tokio::test]
    async fn manages_auto_models() {
        let agent = Agent::new().await;
        let (auto, big, small) = auto_model(&agent).await;
        let create = async |name: &str, tiers: Value| {
            let body = json!({ "name": name, "tiers": tiers });
            agent
                .call("POST", "/auto-models", Some(1), Some(body))
                .await
                .0
        };

        // A route for each tier, and only routes.
        let bad = StatusCode::BAD_REQUEST;
        assert_eq!(create("x", json!({ "plan": big })).await, bad);
        assert_eq!(
            create("x", json!({ "plan": big, "implement": auto })).await,
            bad
        );
        assert_eq!(
            create("x", json!({ "plan": big, "implement": 999 })).await,
            bad
        );
        assert_eq!(
            create(" ", json!({ "plan": big, "implement": small })).await,
            bad
        );
        let unknown = json!({ "plan": big, "implement": small, "review": small });
        assert_eq!(create("x", unknown).await, StatusCode::UNPROCESSABLE_ENTITY);
        // Routes and auto models share their names.
        let taken = create("Big", json!({ "plan": big, "implement": small })).await;
        assert_eq!(taken, StatusCode::CONFLICT);
        // Only the user's own calls.
        let body = json!({ "name": "x", "tiers": { "plan": big, "implement": small } });
        let (code, _) = agent.call("POST", "/auto-models", None, Some(body)).await;
        assert_eq!(code, StatusCode::UNAUTHORIZED);

        let (_, autos) = agent.call("GET", "/auto-models", Some(1), None).await;
        assert_eq!(
            autos,
            json!([{ "id": auto, "name": "Auto", "tiers": { "plan": big, "implement": small } }])
        );
        // The routes are the others.
        let (_, routes) = agent.call("GET", "/routes", Some(1), None).await;
        let names: Vec<&str> = routes
            .as_array()
            .unwrap()
            .iter()
            .map(|route| route["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["Big", "Small"]);
        let path = format!("/routes/{auto}/continue");
        let (code, _) = agent.call("POST", &path, Some(1), None).await;
        assert_eq!(code, StatusCode::NOT_FOUND);

        // Listed after the routes, as a model of the routes provider.
        let (_, providers) = agent.call("GET", "/providers", Some(1), None).await;
        let routes = providers
            .as_array()
            .unwrap()
            .iter()
            .find(|provider| provider["id"] == ROUTES)
            .unwrap();
        assert_eq!(routes["auto_models"], json!([auto.to_string()]));
        let model = &routes["models"][2];
        assert_eq!(model["id"], auto.to_string());
        assert_eq!(model["name"], "Auto");
        // The smaller window of the two: fake-2 doesn't say.
        assert_eq!(model["context_window"], 10_000);
        assert_eq!(
            model["hint"],
            "An auto model, picking a route per request: plan with Big, implement with Small."
        );

        // A route an auto model uses stays.
        let path = format!("/routes/{small}");
        let (code, refused) = agent.call("DELETE", &path, Some(1), None).await;
        assert_eq!(code, StatusCode::CONFLICT);
        assert!(
            refused["error"].as_str().unwrap().contains("Auto"),
            "{refused}"
        );

        let body = json!({ "name": "Swapped", "tiers": { "plan": small, "implement": big } });
        let path = format!("/auto-models/{auto}");
        let (code, updated) = agent.call("PUT", &path, Some(1), Some(body.clone())).await;
        assert_eq!(code, StatusCode::OK, "{updated}");
        assert_eq!(updated["tiers"]["plan"], small);
        // A route isn't an auto model.
        let path = format!("/auto-models/{big}");
        let (code, _) = agent.call("PUT", &path, Some(1), Some(body)).await;
        assert_eq!(code, StatusCode::NOT_FOUND);
        let (code, _) = agent.call("DELETE", &path, Some(1), None).await;
        assert_eq!(code, StatusCode::NOT_FOUND);

        let path = format!("/auto-models/{auto}");
        let (code, _) = agent.call("DELETE", &path, Some(1), None).await;
        assert_eq!(code, StatusCode::NO_CONTENT);
        let path = format!("/routes/{small}");
        let (code, _) = agent.call("DELETE", &path, Some(1), None).await;
        assert_eq!(code, StatusCode::NO_CONTENT);
    }

    /// Starts a session of user 1's on the auto model, as a package would, and waits for its
    /// run to end; its id.
    async fn start(agent: &Agent, text: &str, model: &str) -> i64 {
        let start = json!({ "user": 1, "title": "t", "text": text, "model": model });
        let (code, started) = agent
            .call("POST", "/automations/sessions", None, Some(start))
            .await;
        assert_eq!(code, StatusCode::CREATED, "{started}");
        let id = started["id"].as_i64().unwrap();
        agent.ended(id).await;
        id
    }

    async fn send(agent: &Agent, id: i64, text: &str) {
        assert_eq!(agent.send(id, text).await, StatusCode::ACCEPTED);
        agent.ended(id).await;
    }

    /// The tier of each reply of the session; `-` for none.
    async fn tiers(agent: &Agent, id: i64) -> Vec<String> {
        let messages = agent.messages(id).await;
        let replies = messages
            .iter()
            .filter(|message| message["role"] == "assistant");
        replies
            .map(|reply| {
                reply["served_by"]["tier"]
                    .as_str()
                    .unwrap_or("-")
                    .to_owned()
            })
            .collect()
    }

    /// The session's phase and the tier chosen for its next request, as the list has them.
    async fn phase(agent: &Agent, id: i64) -> (Value, Value) {
        let (_, list) = agent.call("GET", "/sessions", Some(1), None).await;
        let session = list
            .as_array()
            .unwrap()
            .iter()
            .find(|session| session["id"] == id)
            .unwrap()
            .clone();
        (session["phase"].clone(), session["next_phase"].clone())
    }

    /// A turn plans until a file is edited, then implements; each new turn plans again, unless
    /// the user chose the tier of the next request.
    #[tokio::test]
    async fn picks_the_tier_by_the_phase() {
        let agent = Agent::new().await;
        let (auto, _, _) = auto_model(&agent).await;
        let id = start(&agent, "edit", "Auto").await;
        assert_eq!(tiers(&agent, id).await, ["plan", "implement"]);
        assert_eq!(phase(&agent, id).await, (json!("implement"), Value::Null));
        let messages = agent.messages(id).await;
        assert_eq!(
            messages.last().unwrap()["served_by"],
            json!({ "provider": "fake", "model": "fake-2", "route": "Small", "tier": "implement" })
        );

        // A new turn plans again, and an edit that failed doesn't count.
        send(&agent, id, "edit badly").await;
        assert_eq!(tiers(&agent, id).await[2..], ["plan", "plan"]);
        assert_eq!(phase(&agent, id).await.0, "plan");

        // The user's choice goes first, and stays the phase for the turn.
        let path = format!("/sessions/{id}/phase");
        let next = json!({ "next": "implement" });
        let (code, _) = agent.call("PUT", &path, Some(1), Some(next.clone())).await;
        assert_eq!(code, StatusCode::NO_CONTENT);
        assert_eq!(phase(&agent, id).await, (json!("plan"), json!("implement")));
        send(&agent, id, "end").await;
        assert_eq!(tiers(&agent, id).await[4..], ["implement"]);
        assert_eq!(phase(&agent, id).await, (json!("implement"), Value::Null));
        send(&agent, id, "end").await;
        assert_eq!(tiers(&agent, id).await[5..], ["plan"]);
        // Taken back.
        let (code, _) = agent.call("PUT", &path, Some(1), Some(next.clone())).await;
        assert_eq!(code, StatusCode::NO_CONTENT);
        let back = json!({ "next": null });
        let (code, _) = agent.call("PUT", &path, Some(1), Some(back)).await;
        assert_eq!(code, StatusCode::NO_CONTENT);
        assert_eq!(phase(&agent, id).await.1, Value::Null);
        // The user's own sessions, with their own calls, and only tiers there are.
        let (code, _) = agent.call("PUT", &path, Some(2), Some(next.clone())).await;
        assert_eq!(code, StatusCode::NOT_FOUND);
        let (code, _) = agent.call("PUT", &path, None, Some(next)).await;
        assert_eq!(code, StatusCode::UNAUTHORIZED);
        let review = json!({ "next": "review" });
        let (code, _) = agent.call("PUT", &path, Some(1), Some(review)).await;
        assert_eq!(code, StatusCode::UNPROCESSABLE_ENTITY);

        // A compaction's summary is written by the side tier, and leaves the phase as it is.
        send(&agent, id, "which model").await;
        let path = format!("/sessions/{id}/compact");
        let body = json!({ "provider": ROUTES, "model": auto.to_string() });
        let (code, _) = agent.call("POST", &path, Some(1), Some(body)).await;
        assert_eq!(code, StatusCode::OK);
        agent.ended(id).await;
        let messages = agent.messages(id).await;
        let summary = messages.last().unwrap()["content"][0]["text"]
            .as_str()
            .unwrap();
        assert!(summary.ends_with("summary by fake-2"), "{summary}");
        assert_eq!(phase(&agent, id).await.0, "plan");
    }

    /// A subagent's requests go to the side tier, and keep no phase; a model that isn't an auto
    /// model doesn't go through the router.
    #[tokio::test]
    async fn subagents_and_other_models_keep_no_phase() {
        let agent = Agent::new().await;
        let (auto, _, _) = auto_model(&agent).await;
        let parent = start(&agent, "end", "Auto").await;
        let model = crate::sessions::ModelChoice {
            provider: Some(ROUTES.into()),
            model: Some(auto.to_string()),
            effort: None,
        };
        let subagent = crate::sessions::insert_subagent(
            &agent.state,
            User(1),
            parent,
            "call",
            "sub",
            model.clone(),
            None,
        )
        .await
        .unwrap()
        .id;
        let user = User(1);
        let sent = "edit".to_owned();
        // Not following its events doesn't stop the run.
        let _ =
            crate::sessions::start_turn(&agent.state, user, subagent, &sent, vec![], model, crate::sessions::Sender::User)
                .await
                .unwrap();
        agent.ended(subagent).await;
        assert_eq!(tiers(&agent, subagent).await, ["implement", "implement"]);
        let kept: Option<String> = sqlx::query_scalar("SELECT phase FROM sessions WHERE id = ?")
            .bind(subagent)
            .fetch_one(&agent.db)
            .await
            .unwrap();
        assert_eq!(kept, None);

        let id = start(&agent, "edit", "Fake 1").await;
        let messages = agent.messages(id).await;
        assert_eq!(
            messages.last().unwrap()["served_by"],
            json!({ "provider": "fake", "model": "fake-1" })
        );
        assert_eq!(phase(&agent, id).await, (Value::Null, Value::Null));
    }

    /// A side job stays on the tier its parent was at, whose model has read the conversation.
    #[tokio::test]
    async fn a_side_job_keeps_its_parents_tier() {
        let agent = Agent::new().await;
        let (auto, _, _) = auto_model(&agent).await;
        let parent = start(&agent, "say hello", "Auto").await;
        let model = crate::sessions::ModelChoice {
            provider: Some(ROUTES.into()),
            model: Some(auto.to_string()),
            effort: None,
        };
        let at = agent.messages(parent).await.last().unwrap()["id"].as_i64();
        let job = crate::sessions::insert_subagent(
            &agent.state,
            User(1),
            parent,
            "call",
            "job",
            model,
            at,
        )
        .await
        .unwrap()
        .id;
        assert_eq!(agent.send(job, "edit").await, StatusCode::ACCEPTED);
        agent.ended(job).await;
        assert_eq!(tiers(&agent, job).await, ["plan", "plan"]);
        assert_eq!(phase(&agent, job).await.0, "plan");
    }

    /// A tier's route stops at its usage limit, with the route's message.
    #[tokio::test]
    async fn a_limited_tier_stops_its_runs() {
        let agent = Agent::new().await;
        auto_model(&agent).await;
        let routes = agent.state.providers.routes();
        routes.note_limit("fake", "You've hit your limit", Some(4_102_444_800));
        let start = json!({ "user": 1, "title": "t", "text": "end", "model": "Auto" });
        let (_, started) = agent
            .call("POST", "/automations/sessions", None, Some(start))
            .await;
        let status = agent.ended(started["id"].as_i64().unwrap()).await;
        let error = status["last_error"].as_str().unwrap();
        assert!(
            error.starts_with("Stopped: the usage limit of fake"),
            "{error}"
        );
        assert!(error.contains("“Big”"), "{error}");
    }

    #[test]
    fn only_successful_edits_count() {
        let calls = |names: &[&str]| -> Vec<(String, String, Value)> {
            let calls = names.iter().enumerate();
            calls
                .map(|(i, name)| (i.to_string(), name.to_string(), json!({})))
                .collect()
        };
        let results = |errors: &[bool]| -> HashMap<String, (Vec<Block>, bool)> {
            let results = errors.iter().enumerate();
            results
                .map(|(i, error)| (i.to_string(), (vec![], *error)))
                .collect()
        };
        let read = calls(&["shared_read_file", "environment_edit_file"]);
        assert!(edited(&read, &results(&[false, false])));
        assert!(!edited(&read, &results(&[false, true])));
        // A call that didn't run.
        assert!(!edited(&read, &results(&[false])));
        let others = calls(&["shared_read_file", "environment_shell"]);
        assert!(!edited(&others, &results(&[false, false])));
    }

    /// Asked directly, as the quick jobs ask, an auto model answers with its side tier.
    #[tokio::test]
    async fn quick_jobs_use_the_side_tier() {
        let agent = Agent::new().await;
        let (auto, _, _) = auto_model(&agent).await;
        let request = MessagesRequest {
            model: auto.to_string(),
            effort: None,
            system: None,
            messages: vec![],
            tools: vec![],
            session: None,
            branch_of: None,
        };
        let providers = &agent.state.providers;
        let (served, answer) = providers.answer(ROUTES, &request, None).await.unwrap();
        assert_eq!(served.tier, Some(Tier::SIDE));
        assert_eq!(served.route.as_deref(), Some("Small"));
        assert_eq!((&*served.provider, &*served.model), ("fake", "fake-2"));
        assert!(answer.collect::<Vec<_>>().await.last().unwrap().is_last());
        let (served, _) = providers
            .answer(ROUTES, &request, Some(Tier::Plan))
            .await
            .unwrap();
        assert_eq!(served.model, "fake-1");
    }
}
