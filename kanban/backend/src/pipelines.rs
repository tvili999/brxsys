//! Each column's pipeline: a graph of nodes that the editor draws freely. A task entering the
//! column starts at the start node and follows the links out of the nodes' outputs:
//!
//! - `agent`: an agent session with a prompt; its outputs are `success` and `failure`. An agent
//!   that needs an answer isn't finished: it asks, and goes on along one of the two once it is.
//!   Links can lead back to an earlier step, for feedback: a failed check to a fixer, the fixer
//!   back to the check. A round limit stops such a loop.
//! - `script`: a run of a script in the scripts package (see `scripts.rs`), with params whose
//!   strings may hold placeholders (see [`PLACEHOLDERS`]); outputs `success` (it exited 0) and
//!   `failure` (anything else). It has no round limit, so a loop needs an agent step in it too.
//! - `join`: where several links come into one node. It goes on when all of them have arrived,
//!   or when any one has (e.g. a check reached first from the step it checks, later from a fixer).
//!
//! An output linked to several nodes goes on to all of them at once; there's no parallel node. A
//! node's input takes one link: several go through a join, which the editor puts in by itself.
//! - `move` and `fail`: the ends. Move the task to a column (the run succeeded or failed), or flag
//!   it where it is.
//!
//! Only the configuration lives here; `automations.rs` runs it. The editor saves a column's
//! pipeline whole. Of the other packages a pipeline knows only names: a model of the agent's, a
//! script of the scripts package's.

use std::collections::{HashMap, HashSet};

use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, put},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{FromRow, SqliteConnection};

use crate::{
    AppState, boards,
    error::{ApiError, line, text, tone},
    events::{Change, NewEvent},
    user::User,
};

const MAX_NODES: usize = 50;
const MAX_EDGES: usize = 200;
const MAX_NAME: usize = 60;
const MAX_PROMPT: usize = 20_000;
/// How far from the origin a node can be put on the canvas.
const MAX_COORD: f64 = 10_000.0;
/// How many times one agent step may run in one run, e.g. round a feedback loop.
const MAX_ROUNDS: i64 = 20;
/// The most times the watchdog may nudge a step (see `automations.rs`).
const MAX_NUDGES: i64 = 10;

/// The longest script name: the scripts package's names are at most 64 characters.
const MAX_SCRIPT: usize = 64;
/// The most a script step's params may take, as JSON.
const MAX_PARAMS: usize = 20_000;
/// A script step's `timeout_s`, as the scripts package takes it.
const MAX_TIMEOUT_S: i64 = 3600;

const KINDS: &[&str] = &["start", "agent", "script", "join", "move", "fail"];

/// What a script step's params may say in their strings, filled in as the step starts.
pub const PLACEHOLDERS: &[&str] = &[
    "{task.id}",
    "{task.title}",
    "{board.id}",
    "{column.id}",
    "{run.id}",
    "{step.id}",
];

/// Whether a node of this kind is a step of a run: an agent or a script.
pub fn is_step(kind: &str) -> bool {
    matches!(kind, "agent" | "script")
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Node {
    pub id: i64,
    /// One of [`KINDS`].
    pub kind: String,
    pub name: String,
    pub x: f64,
    pub y: f64,
    /// What's set for its kind, with every field filled in; see [`config`].
    pub config: Value,
    /// The column a `move` node moves the task to; `None` until it's picked, or once the column
    /// is deleted.
    pub target_column_id: Option<i64>,
    /// What that column was called, in a run's copy only: the column may be gone by the time
    /// someone looks at the run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_column_name: Option<String>,
}

#[derive(FromRow)]
struct NodeRow {
    id: i64,
    kind: String,
    name: String,
    x: f64,
    y: f64,
    config: String,
    target_column_id: Option<i64>,
}

/// A link from one of a node's outputs into another node.
#[derive(Serialize, Deserialize, FromRow, Debug, Clone, PartialEq)]
pub struct Edge {
    #[sqlx(rename = "from_node_id")]
    pub from: i64,
    /// Which of `from`'s [`outputs`].
    #[sqlx(rename = "from_port")]
    pub port: String,
    #[sqlx(rename = "to_node_id")]
    pub to: i64,
}

/// A column's pipeline. A column that never had one has an empty pipeline, which does nothing.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Pipeline {
    pub column_id: i64,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    /// When it was last saved; `None` if never.
    pub updated_at: Option<String>,
}

/// The outputs a node has, which links leave from.
pub fn outputs(kind: &str) -> Vec<String> {
    match kind {
        "start" | "join" => vec!["next".into()],
        "agent" | "script" => ["success", "failure"].map(String::from).into(),
        _ => Vec::new(),
    }
}

/// Whether links can lead into a node: anything but the start.
fn has_input(kind: &str) -> bool {
    kind != "start"
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/boards/{id}/pipelines", get(of_board_handler))
        .route("/columns/{id}/pipeline", put(save))
}

/// A column's pipeline as it's saved.
pub async fn of_column(conn: &mut SqliteConnection, column_id: i64) -> Result<Pipeline, ApiError> {
    let updated_at: Option<String> =
        sqlx::query_scalar("SELECT updated_at FROM pipelines WHERE column_id = ?")
            .bind(column_id)
            .fetch_optional(&mut *conn)
            .await?;
    let nodes: Vec<NodeRow> = sqlx::query_as(
        "SELECT id, kind, name, x, y, config, target_column_id
         FROM pipeline_nodes WHERE column_id = ? ORDER BY id",
    )
    .bind(column_id)
    .fetch_all(&mut *conn)
    .await?;
    let edges: Vec<Edge> = sqlx::query_as(
        "SELECT e.from_node_id, e.from_port, e.to_node_id FROM pipeline_edges e
         JOIN pipeline_nodes n ON n.id = e.from_node_id
         WHERE n.column_id = ? ORDER BY e.from_node_id, e.from_port, e.to_node_id",
    )
    .bind(column_id)
    .fetch_all(&mut *conn)
    .await?;
    Ok(Pipeline {
        column_id,
        nodes: nodes
            .into_iter()
            .map(|row| Node {
                id: row.id,
                kind: row.kind,
                name: row.name,
                x: row.x,
                y: row.y,
                config: serde_json::from_str(&row.config).unwrap_or_else(|_| json!({})),
                target_column_id: row.target_column_id,
                target_column_name: None,
            })
            .collect(),
        edges,
        updated_at,
    })
}

/// Fills in what the columns of a run's move nodes are called, where its copy doesn't say yet. One
/// that's gone is named by its deletion's event.
pub async fn name_targets(
    conn: &mut SqliteConnection,
    pipeline: &mut Pipeline,
) -> Result<(), ApiError> {
    for node in &mut pipeline.nodes {
        let Some(target) = node.target_column_id else {
            continue;
        };
        if node.target_column_name.is_some() {
            continue;
        }
        node.target_column_name = sqlx::query_scalar("SELECT name FROM columns WHERE id = ?")
            .bind(target)
            .fetch_optional(&mut *conn)
            .await?;
        if node.target_column_name.is_none() {
            let deletion: Option<String> = sqlx::query_scalar(
                "SELECT summary FROM events
                 WHERE kind = 'column.deleted' AND json_extract(data, '$.column_id') = ?",
            )
            .bind(target)
            .fetch_optional(&mut *conn)
            .await?;
            node.target_column_name = deletion.as_deref().and_then(boards::deleted_name);
        }
    }
    Ok(())
}

/// Every column's pipeline on a board, in the columns' order.
pub async fn of_board(
    conn: &mut SqliteConnection,
    board_id: i64,
) -> Result<Vec<Pipeline>, ApiError> {
    let mut pipelines = Vec::new();
    for column in boards::columns(conn, board_id).await? {
        pipelines.push(of_column(conn, column.id).await?);
    }
    Ok(pipelines)
}

async fn of_board_handler(
    _: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Vec<Pipeline>>, ApiError> {
    let mut conn = state.db.acquire().await?;
    boards::find(&mut conn, id).await?;
    Ok(Json(of_board(&mut conn, id).await?))
}

/// A node as the editor sends it. `key` names it for the links: a saved node's id as text, or
/// anything else for a new one. A saved node left out is deleted.
#[derive(Deserialize)]
struct NodeInput {
    #[serde(default)]
    id: Option<i64>,
    key: String,
    kind: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    x: f64,
    #[serde(default)]
    y: f64,
    #[serde(default)]
    config: Value,
    #[serde(default)]
    target_column_id: Option<i64>,
}

/// A link, by the nodes' keys.
#[derive(Deserialize)]
struct EdgeInput {
    from: String,
    port: String,
    to: String,
}

#[derive(Deserialize)]
struct PipelineInput {
    #[serde(default)]
    nodes: Vec<NodeInput>,
    #[serde(default)]
    edges: Vec<EdgeInput>,
}

fn bad(message: String) -> ApiError {
    ApiError::BadRequest(message)
}

/// One of `allowed`, or a 400 naming them.
fn one_of(what: &str, value: &str, allowed: &[&str]) -> Result<(), ApiError> {
    if allowed.contains(&value) {
        Ok(())
    } else {
        Err(bad(format!(
            "the {what} must be one of {}",
            allowed.join(", ")
        )))
    }
}

/// A short name, on one line, maybe empty: of a model, an icon, a node other than a step.
fn short(what: &str, value: &str, max: usize) -> Result<String, ApiError> {
    let value = value.trim();
    if value.chars().count() > max || value.chars().any(char::is_control) {
        return Err(bad(format!(
            "the {what} must be at most {max} characters on one line"
        )));
    }
    Ok(value.to_owned())
}

/// A node's settings for its kind, checked, with what's left out filled in, so a saved node always
/// has them all. Fields of the wrong type count as left out.
fn config(kind: &str, what: &str, raw: &Value) -> Result<Value, ApiError> {
    let string = |key: &str, default: &str| {
        raw.get(key)
            .and_then(Value::as_str)
            .unwrap_or(default)
            .to_owned()
    };
    let number = |key: &str, default: i64, range: std::ops::RangeInclusive<i64>, label: &str| {
        let n = raw.get(key).and_then(Value::as_i64).unwrap_or(default);
        if range.contains(&n) {
            Ok(n)
        } else {
            Err(bad(format!(
                "{what}: the {label} must be from {} to {}",
                range.start(),
                range.end()
            )))
        }
    };
    Ok(match kind {
        "agent" => {
            let prompt = string("prompt", "");
            text("prompt", &prompt, MAX_PROMPT)?;
            let approvals = string("approvals", "relaxed");
            one_of("approvals", &approvals, &["ask", "relaxed"])?;
            let icon = short("icon", &string("icon", "bot"), 40)?;
            json!({
                "prompt": prompt,
                "color": tone(&string("color", "accent"))?,
                "icon": if icon.is_empty() { "bot".into() } else { icon },
                "model": short("model", &string("model", ""), 100)?,
                "approvals": approvals,
                "max_rounds": number("max_rounds", 3, 1..=MAX_ROUNDS, "rounds")?,
                "max_nudges": number("max_nudges", 3, 0..=MAX_NUDGES, "nudges")?,
            })
        }
        "script" => {
            let script = string("script", "");
            let script = line("script", &script, MAX_SCRIPT).map_err(|_| {
                bad(format!(
                    "{what}: pick a script (a name of at most {MAX_SCRIPT} characters)"
                ))
            })?;
            let params = match raw.get("params") {
                None | Some(Value::Null) => json!({}),
                Some(params @ Value::Object(_)) => params.clone(),
                Some(_) => return Err(bad(format!("{what}: the params must be a JSON object"))),
            };
            if params.to_string().len() > MAX_PARAMS {
                return Err(bad(format!(
                    "{what}: the params must be at most {MAX_PARAMS} characters as JSON"
                )));
            }
            let timeout_s = match raw.get("timeout_s") {
                None | Some(Value::Null) => Value::Null,
                Some(_) => json!(number("timeout_s", 0, 1..=MAX_TIMEOUT_S, "timeout")?),
            };
            let icon = short("icon", &string("icon", "terminal"), 40)?;
            json!({
                "script": script,
                "params": params,
                "timeout_s": timeout_s,
                "color": tone(&string("color", "accent"))?,
                "icon": if icon.is_empty() { "terminal".into() } else { icon },
            })
        }
        "join" => {
            let mode = string("mode", "all");
            one_of("join's mode", &mode, &["all", "any"])?;
            json!({ "mode": mode })
        }
        "move" => {
            let outcome = string("outcome", "success");
            one_of("outcome", &outcome, &["success", "failure"])?;
            json!({ "outcome": outcome })
        }
        _ => json!({}),
    })
}

/// Refuses loops that have no agent step in them. Feedback loops go through agent steps, which
/// have a round limit; a loop of only joins (or scripts, which have none) could go round forever.
fn check_loops(nodes: &[Node], edges: &[(usize, String, usize)]) -> Result<(), ApiError> {
    let plain: Vec<(usize, usize)> = edges
        .iter()
        .filter(|(from, _, to)| nodes[*from].kind != "agent" && nodes[*to].kind != "agent")
        .map(|(from, _, to)| (*from, *to))
        .collect();
    let mut before = vec![0usize; nodes.len()];
    for &(_, to) in &plain {
        before[to] += 1;
    }
    let mut ready: Vec<usize> = (0..nodes.len()).filter(|&i| before[i] == 0).collect();
    let mut seen = 0;
    while let Some(node) = ready.pop() {
        seen += 1;
        for &(from, to) in &plain {
            if from == node {
                before[to] -= 1;
                if before[to] == 0 {
                    ready.push(to);
                }
            }
        }
    }
    if seen == nodes.len() {
        Ok(())
    } else {
        Err(bad(
            "the links go round in a loop with no agent step in it, which would never end".into(),
        ))
    }
}

async fn save(
    user: User,
    State(state): State<AppState>,
    Path(column_id): Path<i64>,
    Json(body): Json<PipelineInput>,
) -> Result<Json<Pipeline>, ApiError> {
    if body.nodes.len() > MAX_NODES {
        return Err(bad(format!(
            "a pipeline can have at most {MAX_NODES} nodes"
        )));
    }
    if body.edges.len() > MAX_EDGES {
        return Err(bad(format!(
            "a pipeline can have at most {MAX_EDGES} links"
        )));
    }
    let mut change = Change::begin(&state, &user).await?;
    let column = boards::column(change.conn(), column_id).await?;
    let on_board: HashSet<i64> = boards::columns(change.conn(), column.board_id)
        .await?
        .into_iter()
        .map(|c| c.id)
        .collect();
    let before = of_column(change.conn(), column_id).await?;
    let saved: HashSet<i64> = before.nodes.iter().map(|node| node.id).collect();

    let mut keys = HashMap::new();
    let mut nodes = Vec::with_capacity(body.nodes.len());
    for (index, input) in body.nodes.into_iter().enumerate() {
        if keys.insert(input.key.clone(), index).is_some() {
            return Err(bad(format!("two nodes have the key “{}”", input.key)));
        }
        if let Some(id) = input.id
            && !saved.contains(&id)
        {
            return Err(bad(format!("node {id} isn't in this column's pipeline")));
        }
        let kind = input.kind.as_str();
        one_of("node kind", kind, KINDS)?;
        // Steps need a name; the other nodes show what they do when they have none. A script step
        // is named after its script unless it's given a name.
        let name = if kind == "agent" {
            line("step name", &input.name, MAX_NAME)?
        } else if kind == "script" && input.name.trim().is_empty() {
            let script = input.config.get("script").and_then(Value::as_str);
            let script = script.unwrap_or_default().trim();
            script
                .chars()
                .filter(|c| !c.is_control())
                .take(MAX_NAME)
                .collect()
        } else {
            short("name", &input.name, MAX_NAME)?
        };
        let what = if name.is_empty() {
            format!("a {kind} node")
        } else {
            format!("“{name}”")
        };
        if !(input.x.is_finite() && input.y.is_finite()) {
            return Err(bad(format!("{what}: no place on the canvas")));
        }
        let config = config(kind, &what, &input.config)?;
        // A move node may be saved before its column is picked; it's kept only on move nodes.
        let target_column_id = match (kind, input.target_column_id) {
            ("move", Some(id)) if id == column_id => {
                return Err(bad(format!("{what}: the task is already in this column")));
            }
            ("move", Some(id)) if !on_board.contains(&id) => {
                return Err(bad(format!("{what}: the column must be on the same board")));
            }
            ("move", id) => id,
            _ => None,
        };
        nodes.push(Node {
            id: input.id.unwrap_or(0),
            kind: kind.to_owned(),
            name,
            x: input.x.clamp(-MAX_COORD, MAX_COORD),
            y: input.y.clamp(-MAX_COORD, MAX_COORD),
            config,
            target_column_id,
            target_column_name: None,
        });
    }
    let starts = nodes.iter().filter(|node| node.kind == "start").count();
    if !nodes.is_empty() && starts != 1 {
        return Err(bad("a pipeline has one start node".into()));
    }

    let mut edges: Vec<(usize, String, usize)> = Vec::new();
    for edge in &body.edges {
        let index = |key: &String| {
            keys.get(key)
                .copied()
                .ok_or_else(|| bad(format!("no node has the key “{key}”")))
        };
        let (from, to) = (index(&edge.from)?, index(&edge.to)?);
        if from == to {
            return Err(bad("a node can't link to itself".into()));
        }
        if !outputs(&nodes[from].kind).contains(&edge.port) {
            return Err(bad(format!(
                "a {} node has no output “{}”",
                nodes[from].kind, edge.port
            )));
        }
        if !has_input(&nodes[to].kind) {
            return Err(bad("nothing can link into the start".into()));
        }
        let edge = (from, edge.port.clone(), to);
        if !edges.contains(&edge) {
            edges.push(edge);
        }
    }
    for (index, node) in nodes.iter().enumerate() {
        if node.kind != "join" && edges.iter().filter(|(_, _, to)| *to == index).count() > 1 {
            return Err(bad(format!(
                "“{}” can have only one link coming in; several go through a join",
                if node.name.is_empty() {
                    &node.kind
                } else {
                    &node.name
                }
            )));
        }
    }
    check_loops(&nodes, &edges)?;

    // Write it: the pipeline's row, then nodes (kept ones updated, others deleted, new ones
    // added in the order sent, so their ids follow it), then the links afresh.
    sqlx::query("INSERT INTO pipelines (column_id) VALUES (?) ON CONFLICT (column_id) DO NOTHING")
        .bind(column_id)
        .execute(change.conn())
        .await?;
    let kept: HashSet<i64> = nodes.iter().map(|n| n.id).filter(|&id| id != 0).collect();
    for gone in saved.difference(&kept) {
        sqlx::query("DELETE FROM pipeline_nodes WHERE id = ?")
            .bind(gone)
            .execute(change.conn())
            .await?;
    }
    let mut ids = Vec::with_capacity(nodes.len());
    for node in &nodes {
        let id: i64 = sqlx::query_scalar(if node.id == 0 {
            "INSERT INTO pipeline_nodes (column_id, kind, name, x, y, config, target_column_id)
             VALUES (?2, ?3, ?4, ?5, ?6, ?7, ?8)
             RETURNING id"
        } else {
            "UPDATE pipeline_nodes SET kind = ?3, name = ?4, x = ?5, y = ?6, config = ?7,
                 target_column_id = ?8, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE id = ?1 AND column_id = ?2
             RETURNING id"
        })
        .bind(node.id)
        .bind(column_id)
        .bind(&node.kind)
        .bind(&node.name)
        .bind(node.x)
        .bind(node.y)
        .bind(node.config.to_string())
        .bind(node.target_column_id)
        .fetch_one(change.conn())
        .await?;
        ids.push(id);
    }
    sqlx::query(
        "DELETE FROM pipeline_edges
         WHERE from_node_id IN (SELECT id FROM pipeline_nodes WHERE column_id = ?)",
    )
    .bind(column_id)
    .execute(change.conn())
    .await?;
    for (from, port, to) in &edges {
        sqlx::query(
            "INSERT INTO pipeline_edges (from_node_id, from_port, to_node_id) VALUES (?, ?, ?)",
        )
        .bind(ids[*from])
        .bind(port)
        .bind(ids[*to])
        .execute(change.conn())
        .await?;
    }

    let after = of_column(change.conn(), column_id).await?;
    // Saving what's there already changes nothing: the transaction is dropped, so no event, and
    // the old save time stays.
    if same_config(&before, &after) {
        return Ok(Json(before));
    }
    sqlx::query(
        "UPDATE pipelines SET updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE column_id = ?",
    )
    .bind(column_id)
    .execute(change.conn())
    .await?;
    let after = of_column(change.conn(), column_id).await?;
    let steps = after.nodes.iter().filter(|n| is_step(&n.kind)).count();
    change
        .record(NewEvent {
            board_id: Some(column.board_id),
            task_id: None,
            kind: "pipeline.updated",
            summary: format!(
                "edited the pipeline of {} ({steps} step{})",
                column.name,
                if steps == 1 { "" } else { "s" }
            ),
            data: json!({ "column_id": column_id, "steps": steps }),
        })
        .await?;
    change.commit(&state).await?;
    Ok(Json(after))
}

/// Whether two pipelines are configured alike, whenever they were saved.
fn same_config(a: &Pipeline, b: &Pipeline) -> bool {
    a.nodes == b.nodes
        && a.edges == b.edges
        // A pipeline never saved and one saved empty are alike, but saving makes it.
        && a.updated_at.is_some() == b.updated_at.is_some()
}
