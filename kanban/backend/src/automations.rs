//! Running the pipelines (see `pipelines.rs`). A task entering a column with a pipeline starts a
//! run, which keeps a copy of the pipeline and follows it: each agent step it reaches is a step of
//! the run, done by a session in the agent package (see `agent.rs`), started for the user whose
//! move set the run off, in their `.automations` folder. The session is told to follow the
//! kanban's `automation-step` skill (see `skills.rs`), and reports how the step went over HTTP with
//! the step's token (`POST /api/steps/{id}/finish`); the run goes on along that output.
//!
//! A script step is a run of a script in the scripts package instead (see `scripts.rs`), started
//! for the same user as soon as the run reaches it: script steps don't wait in the queue, don't
//! count against the limits and have no round limit. The automations ask the scripts package about
//! its run every few seconds, so a restart of either package loses nothing; exit 0 goes on along
//! `success`, anything else (or a run that's gone) along `failure`, with the run's status, exit code
//! and the end of its output as the step's report.
//!
//! Runs and steps are kept however they end, a step that ran again in a loop as a step of its
//! own; only the sessions go, when their task is closed (moved to a done column) or deleted.
//!
//! - A step waits in the queue while the limits (see `settings.rs`) don't let it start.
//! - A step that runs more rounds in one run than its node allows isn't started: the run fails
//!   there, a hard cutoff the agent never hears of.
//! - An agent that stops without reporting leaves its step waiting; it goes on once the agent
//!   reports, whenever that is. The watchdog nudges it, by why its last run ended: after the
//!   round limit it tells it to go on at once, after an error once a backoff has passed (30 s,
//!   2 min, then 10 min), and after it ended its turn it asks it to finish and report. One that
//!   waits for an approval, or that someone stopped, is left alone. Every message counts toward
//!   the node's `max_nudges` (0 turns the watchdog off); a stop past it fails the run.
//! - A failure output that leads nowhere flags the task; a success output that leads nowhere just
//!   ends that branch. A run whose branches have all ended succeeds.
//! - A move node ends the run and moves the task, which starts the next column's pipeline; a fail
//!   node ends it and flags the task. Either stops the run's other branches.
//! - The task leaving the column some other way stops the run, keeping its sessions. A run that
//!   ends stops its script steps' runs.
//!
//! A step's session usually still answers when it reports, and may finish its answer. Its subagents
//! would go on working after that, so they're stopped before the run goes on to the next step.
//!
//! Joins: a link into a join is either one that can arrive before the join ever went on (its
//! source is reachable from the start without passing the join), or one that comes round a loop
//! through the join itself, such as a fixer's going back to the check. A loop's link makes the
//! join go on whenever it arrives. Of the others, an "all" join waits for each to arrive, and an
//! "any" join goes on at the first and lets the rest arrive without going on again; either then
//! starts afresh, for a loop around the whole join.
//!
//! Tasks in flight: automations finish the tasks they work on before taking up others. A task
//! gets in flight when its board has fewer in flight than the limit per board and it's next in
//! the board's line: the columns from right to left, in each the cards from top to bottom. It
//! stays in while its runs go on, also from column to column as the automation moves it (the run
//! a move node starts takes it over), and while a step waits for an answer. It's out once its run
//! ends otherwise: flagged, moved to a column without a pipeline, the pipeline done, or a person
//! moving or deleting it. Its next run then waits in the line again, at its new place.
//!
//! Which queued step starts: on each board, the steps of the tasks in flight first, then the
//! board's line, each task's steps oldest first. Every one must fit the limits in total and per
//! task; one that doesn't is skipped for now. The boards take turns by id, from the one after the
//! board that got the last session (kept in the db, so a restart doesn't reset it); a board with
//! nothing that can start is passed over.
//!
//! A person can also start the pipeline of the task's column again (`POST /api/tasks/{id}/runs`),
//! as if the task had just entered it: a new run from the start, back in the board's line. A task
//! has one run at a time.
//!
//! The automations read the events (see `events.rs`), from where they left off, so a move made
//! while they were busy, or before a restart, is still seen. Everything they do runs one at a
//! time, under one lock.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    time::Duration,
};

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{FromRow, SqliteConnection};
use tokio::sync::{Mutex, broadcast::error::RecvError};

use crate::{
    AppState,
    agent::{Agent, Status},
    boards,
    error::ApiError,
    events::{Change, Event, NewEvent},
    pipelines::{self, Node, Pipeline},
    scripts::{ScriptRun, Scripts, StartRun},
    settings, skills, tasks,
    user::User,
};

/// How often the agents' sessions are checked on.
const CHECK_EVERY: Duration = Duration::from_secs(5);
/// A session's title is cut to this.
const MAX_TITLE: usize = 200;
/// What the agent's summary is cut to.
pub const MAX_SUMMARY: usize = 5_000;
/// How much of a script run's output goes into its step's report: the end of it.
const SCRIPT_OUTPUT: usize = 4_096;
/// How many times the watchdog nudges a step, unless its node says.
const DEFAULT_NUDGES: i64 = 3;
/// How long the watchdog waits after a session's error before it tells it to go on, by how many
/// times it did already; the last one again after that.
const ERROR_BACKOFF: [f64; 3] = [30.0, 120.0, 600.0];
/// The watchdog's message after the round limit or an error.
const GO_ON: &str = "go on";
/// The watchdog's message to a session that ended its turn without reporting.
const NUDGE: &str = "You stopped without reporting how the step went. Finish the step and \
                     report success or failure as the automation-step skill says. If you need a \
                     decision from a person, report failure and say what's needed.";

/// The statuses of steps that hold an agent or are about to, as SQL; a macro, so queries stay
/// `&'static str`.
macro_rules! active {
    () => {
        "('queued', 'running', 'waiting')"
    };
}

pub struct Automations {
    pub agent: Agent,
    pub scripts: Scripts,
    /// The kanban's package name, as the agent knows its skills by it.
    package: String,
    lock: Mutex<()>,
}

#[derive(FromRow, Clone, Debug)]
struct Run {
    id: i64,
    task_id: i64,
    board_id: i64,
    user_id: i64,
    username: String,
    pipeline: String,
    state: String,
    status: String,
}

#[derive(FromRow, Clone, Debug)]
struct Step {
    id: i64,
    run_id: i64,
    node_id: i64,
    name: String,
    status: String,
    session_id: Option<i64>,
}

/// A step that runs or waits, with what the watchdog keeps on it.
#[derive(FromRow)]
struct Watched {
    #[sqlx(flatten)]
    step: Step,
    nudges: i64,
    error_nudges: i64,
    /// Seconds since its session was seen to stop without reporting, if it was.
    stopped_for: Option<f64>,
}

/// A queued step, with its task's place on the board.
#[derive(FromRow)]
struct Queued {
    #[sqlx(flatten)]
    step: Step,
    task_id: i64,
    board_id: i64,
    column_position: i64,
    task_position: i64,
    in_flight: bool,
}

/// A script step whose run goes on, with the run's id once it started.
#[derive(FromRow)]
struct ScriptStep {
    #[sqlx(flatten)]
    step: Step,
    script_run_id: Option<i64>,
}

/// A step being reported, with what the report is checked against.
#[derive(FromRow)]
struct Reporting {
    #[sqlx(flatten)]
    step: Step,
    token: Option<String>,
    run_status: String,
}

/// A step's token: 128 random bits, as hex.
fn new_token() -> Result<String, ApiError> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(ApiError::internal)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Compares tokens in a time that doesn't depend on where they differ. An empty one (a step that
/// never started) matches nothing.
fn same(given: &[u8], expected: &[u8]) -> bool {
    !expected.is_empty()
        && given.len() == expected.len()
        && given
            .iter()
            .zip(expected)
            .fold(0, |diff, (a, b)| diff | (a ^ b))
            == 0
}

/// Where a run's joins are.
#[derive(Serialize, Deserialize, Default)]
struct RunState {
    #[serde(default)]
    joins: HashMap<i64, JoinState>,
}

#[derive(Serialize, Deserialize, Default)]
struct JoinState {
    /// The links (source node and output) that arrived since it started afresh.
    arrived: Vec<(i64, String)>,
    /// Whether it went on since it started afresh.
    fired: bool,
}

/// A run as the task's page shows it.
#[derive(Serialize, FromRow)]
pub struct RunView {
    id: i64,
    task_id: i64,
    column_id: i64,
    column_name: String,
    username: String,
    status: String,
    reason: String,
    started_at: String,
    ended_at: Option<String>,
    #[sqlx(skip)]
    steps: Vec<StepView>,
    /// The pipeline as it was when the run started. Only a run asked for by itself has it: the
    /// prompts make it big.
    #[sqlx(skip)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pipeline: Option<Pipeline>,
}

#[derive(Serialize, FromRow)]
pub struct StepView {
    id: i64,
    run_id: i64,
    node_id: i64,
    name: String,
    round: i64,
    /// `agent` or `script`.
    kind: String,
    status: String,
    agent: Option<String>,
    session_id: Option<i64>,
    session_removed: bool,
    /// The scripts package and its run, for a script step.
    script_package: Option<String>,
    script_run_id: Option<i64>,
    summary: String,
    /// How many times the watchdog nudged it.
    nudges: i64,
    created_at: String,
    started_at: Option<String>,
    ended_at: Option<String>,
}

impl Run {
    fn user(&self) -> User {
        User::new(Some(self.user_id), self.username.clone())
    }

    fn pipeline(&self) -> Result<Pipeline, ApiError> {
        serde_json::from_str(&self.pipeline).map_err(ApiError::internal)
    }

    fn node(&self, id: i64) -> Result<Node, ApiError> {
        self.pipeline()?
            .nodes
            .into_iter()
            .find(|node| node.id == id)
            .ok_or_else(|| ApiError::internal(format!("run {} has no node {id}", self.id)))
    }
}

impl Automations {
    pub fn new(agent: Agent, scripts: Scripts, package: String) -> Self {
        Self {
            agent,
            scripts,
            package,
            lock: Mutex::new(()),
        }
    }

    /// Follows the events for as long as the app runs, and checks on the agents now and then.
    pub async fn follow(state: AppState) {
        let mut events = state.events.subscribe();
        let mut check = tokio::time::interval(CHECK_EVERY);
        loop {
            tokio::select! {
                received = events.recv() => {
                    if let Err(RecvError::Closed) = received {
                        return;
                    }
                }
                _ = check.tick() => state.automations.check_steps(&state).await,
            }
            state.automations.catch_up(&state).await;
        }
    }

    /// Acts on the events since the last one read, then starts what may start.
    pub async fn catch_up(&self, state: &AppState) {
        let _lock = self.lock.lock().await;
        self.act(state).await;
    }

    /// What [`Self::catch_up`] does, under the lock already held. The events come first: a move a
    /// step just made starts the next column's run, which keeps the task in flight, before the
    /// queue is looked at.
    async fn act(&self, state: &AppState) {
        if let Err(err) = self.read_events(state).await {
            tracing::error!(?err, "automations couldn't read the events");
        }
        if let Err(err) = self.schedule(state).await {
            tracing::error!(?err, "automations couldn't start the queued steps");
        }
    }

    async fn read_events(&self, state: &AppState) -> Result<(), ApiError> {
        loop {
            let mut conn = state.db.acquire().await?;
            let last: i64 = sqlx::query_scalar("SELECT last_event FROM automations WHERE id = 1")
                .fetch_one(&mut *conn)
                .await?;
            let events: Vec<Event> = crate::events::after(&mut conn, last, 100).await?;
            drop(conn);
            let Some(newest) = events.last().map(|event| event.id) else {
                return Ok(());
            };
            for event in events {
                if let Err(err) = self.on_event(state, &event).await {
                    tracing::error!(
                        event = event.id,
                        kind = event.kind,
                        ?err,
                        "automation failed"
                    );
                }
            }
            sqlx::query("UPDATE automations SET last_event = ? WHERE id = 1")
                .bind(newest)
                .execute(&state.db)
                .await?;
        }
    }

    async fn on_event(&self, state: &AppState, event: &Event) -> Result<(), ApiError> {
        let Some(task) = event.task_id else {
            if event.kind == "board.deleted" {
                self.forget_missing_tasks(state).await?;
            }
            return Ok(());
        };
        let column = |key: &str| event.data[key].as_i64();
        match event.kind.as_str() {
            "task.created" => {
                if let Some(column) = column("column_id") {
                    self.enter(state, event, task, column).await?;
                }
            }
            // A move to another board is recorded for both; act on it once.
            "task.moved" if event.board_id == column("to_board") => {
                let (Some(from), Some(to)) = (column("from_column"), column("to_column")) else {
                    return Ok(());
                };
                if from != to {
                    self.leave(state, task, "the task left the column").await?;
                    self.enter(state, event, task, to).await?;
                }
            }
            "task.deleted" => {
                self.leave(state, task, "the task was deleted").await?;
                self.remove_sessions(state, task).await?;
            }
            _ => {}
        }
        Ok(())
    }

    /// A task entered a column: a done column closes it, and a pipeline starts a run.
    async fn enter(
        &self,
        state: &AppState,
        event: &Event,
        task_id: i64,
        column_id: i64,
    ) -> Result<(), ApiError> {
        let mut conn = state.db.acquire().await?;
        let Ok(task) = tasks::find(&mut conn, task_id).await else {
            return Ok(());
        };
        // It may have moved on since.
        if task.column_id != column_id {
            return Ok(());
        }
        let column = boards::column(&mut conn, column_id).await?;
        let mut pipeline = pipelines::of_column(&mut conn, column_id).await?;
        pipelines::name_targets(&mut conn, &mut pipeline).await?;
        drop(conn);
        if column.done {
            self.remove_sessions(state, task_id).await?;
        }
        let Some(start) = start_node(&pipeline) else {
            return Ok(());
        };
        // The run goes on as the user who moved it (an automation's own move carries its run's
        // user). A package's move without a user (e.g. `curl` from a VM with its package key)
        // starts nothing, and never falls back to another user: the move flagged the task (see
        // [`flag_userless`]).
        let Some(user_id) = event.actor_id else {
            return Ok(());
        };
        let user = User::new(Some(user_id), event.actor.clone());
        // The automation moved it on: its run's task stays in flight. A person's move puts it
        // back in the line.
        let in_flight = match event.data["by_run"].as_i64() {
            Some(by_run) => {
                sqlx::query_scalar("SELECT in_flight FROM runs WHERE id = ? AND task_id = ?")
                    .bind(by_run)
                    .bind(task_id)
                    .fetch_optional(&state.db)
                    .await?
                    .unwrap_or(false)
            }
            None => false,
        };

        let mut change = Change::begin(state, &user).await?;
        let run_id =
            insert_run(&mut change, task_id, &column, &pipeline, user_id, in_flight).await?;
        change
            .record(NewEvent {
                board_id: Some(column.board_id),
                task_id: Some(task_id),
                kind: "run.started",
                summary: format!(
                    "started the automation of {} for #{task_id} (run {run_id})",
                    column.name
                ),
                data: json!({ "run_id": run_id, "column_id": column_id }),
            })
            .await?;
        change.commit(state).await?;
        self.set_off(state, run_id, start.id).await
    }

    /// Goes on from a new run's start node.
    async fn set_off(&self, state: &AppState, run_id: i64, start: i64) -> Result<(), ApiError> {
        let run = load_run(&state.db, run_id).await?;
        self.go_on(state, &run, start, "next").await?;
        self.settle(state, run_id).await
    }

    /// Starts the pipeline of the task's column again, for the user who asked, and clears the
    /// task's flag. The new run's id. Its agent steps are only queued: the event wakes
    /// [`Self::follow`], which starts what may start.
    async fn run_again(
        &self,
        state: &AppState,
        task_id: i64,
        user: &User,
    ) -> Result<i64, ApiError> {
        let Some(user_id) = user.id else {
            return Err(ApiError::BadRequest(
                "only a user can start an automation: its steps run as that user".into(),
            ));
        };
        let _lock = self.lock.lock().await;
        // A move that hasn't been acted on yet comes first: it may start a run itself.
        self.read_events(state).await?;

        let mut change = Change::begin(state, user).await?;
        let task = tasks::find(change.conn(), task_id).await?;
        let running: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM runs WHERE task_id = ? AND status = 'running' LIMIT 1",
        )
        .bind(task_id)
        .fetch_optional(change.conn())
        .await?;
        if let Some(run) = running {
            return Err(ApiError::Conflict(format!(
                "run {run} of #{task_id} is still going on"
            )));
        }
        let column = boards::column(change.conn(), task.column_id).await?;
        let mut pipeline = pipelines::of_column(change.conn(), column.id).await?;
        pipelines::name_targets(change.conn(), &mut pipeline).await?;
        let Some(start) = start_node(&pipeline) else {
            return Err(ApiError::BadRequest(format!(
                "{} has no pipeline to run",
                column.name
            )));
        };
        // It may be the first one: a move without a user started none.
        let again: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM runs WHERE task_id = ? AND column_id = ?)",
        )
        .bind(task_id)
        .bind(column.id)
        .fetch_one(change.conn())
        .await?;
        let run_id = insert_run(&mut change, task_id, &column, &pipeline, user_id, false).await?;
        sqlx::query("UPDATE tasks SET flag = NULL WHERE id = ?")
            .bind(task_id)
            .execute(change.conn())
            .await?;
        change
            .record(NewEvent {
                board_id: Some(column.board_id),
                task_id: Some(task_id),
                kind: "run.started",
                summary: format!(
                    "started the automation of {} for #{task_id}{} (run {run_id})",
                    column.name,
                    if again { " again" } else { "" }
                ),
                data: json!({
                    "run_id": run_id, "column_id": column.id, "by_hand": true, "again": again,
                }),
            })
            .await?;
        change.commit(state).await?;
        self.set_off(state, run_id, start.id).await?;
        Ok(run_id)
    }

    /// Stops the task's runs that are going on, e.g. as it left their column.
    async fn leave(&self, state: &AppState, task_id: i64, reason: &str) -> Result<(), ApiError> {
        let running: Vec<i64> =
            sqlx::query_scalar("SELECT id FROM runs WHERE task_id = ? AND status = 'running'")
                .bind(task_id)
                .fetch_all(&state.db)
                .await?;
        for run in running {
            self.end(state, run, "stopped", reason, None).await?;
        }
        Ok(())
    }

    /// Goes on from a node's output: to each node it links to. An output that leads nowhere ends
    /// its branch, flagging the task when it's a failure.
    async fn go_on(
        &self,
        state: &AppState,
        run: &Run,
        from: i64,
        port: &str,
    ) -> Result<(), ApiError> {
        let pipeline = run.pipeline()?;
        let targets: Vec<i64> = pipeline
            .edges
            .iter()
            .filter(|edge| edge.from == from && edge.port == port)
            .map(|edge| edge.to)
            .collect();
        if targets.is_empty() && port == "failure" {
            let name = name_of(&pipeline, from);
            let reason = format!("“{name}” failed");
            return self
                .end(state, run.id, "failed", &reason, Some(&reason))
                .await;
        }
        for target in targets {
            // An earlier target may have ended the run.
            if load_run(&state.db, run.id).await?.status != "running" {
                break;
            }
            self.arrive(state, run, target, from, port).await?;
        }
        Ok(())
    }

    async fn arrive(
        &self,
        state: &AppState,
        run: &Run,
        node_id: i64,
        from: i64,
        port: &str,
    ) -> Result<(), ApiError> {
        let node = run.node(node_id)?;
        match node.kind.as_str() {
            "agent" => self.queue(state, run, &node).await,
            // A script that can't start goes on along its failure at once, maybe to more nodes:
            // boxed, as it recurses.
            "script" => Box::pin(self.run_script(state, run, &node)).await,
            "join" => {
                if self.join(state, run, &node, from, port).await? {
                    // Joins lead on to more nodes, maybe other joins: boxed, as it recurses.
                    Box::pin(self.go_on(state, run, node.id, "next")).await?;
                }
                Ok(())
            }
            "move" => {
                let success = node.config["outcome"].as_str() != Some("failure");
                let mut conn = state.db.acquire().await?;
                let target = match node.target_column_id {
                    Some(id) => boards::column(&mut conn, id).await.ok(),
                    None => None,
                };
                drop(conn);
                let Some(target) = target else {
                    // The frontend knows a move that failed by this reason (`pipelineRun.ts`).
                    let reason = "a move had no column to move to".to_owned();
                    return self
                        .end(state, run.id, "failed", &reason, Some(&reason))
                        .await;
                };
                let status = if success { "succeeded" } else { "failed" };
                let reason = format!("moved the task to {}", target.name);
                self.end(state, run.id, status, &reason, None).await?;
                let mut change = Change::begin(state, &run.user()).await?;
                let task = tasks::find(change.conn(), run.task_id).await?;
                // Moved on already by someone else: leave it there.
                let started_in: i64 = sqlx::query_scalar("SELECT column_id FROM runs WHERE id = ?")
                    .bind(run.id)
                    .fetch_one(change.conn())
                    .await?;
                if task.column_id == started_in {
                    let by = format!(" (automation, run {})", run.id);
                    tasks::relocate(&mut change, run.task_id, target.id, None, &by, Some(run.id))
                        .await?;
                    change.commit(state).await?;
                }
                Ok(())
            }
            "fail" => {
                let reason = if node.name.is_empty() || node.name == "Flag the task" {
                    "the automation flagged it".to_owned()
                } else {
                    format!("the automation flagged it: {}", node.name)
                };
                self.end(state, run.id, "failed", &reason, Some(&reason))
                    .await
            }
            _ => Ok(()),
        }
    }

    /// A link arrived at a join; whether the join goes on (see the module's docs).
    async fn join(
        &self,
        state: &AppState,
        run: &Run,
        join: &Node,
        from: i64,
        port: &str,
    ) -> Result<bool, ApiError> {
        let pipeline = run.pipeline()?;
        let before = reachable_without(&pipeline, join.id);
        let first: HashSet<(i64, String)> = pipeline
            .edges
            .iter()
            .filter(|edge| edge.to == join.id && before.contains(&edge.from))
            .map(|edge| (edge.from, edge.port.clone()))
            .collect();
        let link = (from, port.to_owned());
        if !first.contains(&link) {
            return Ok(true);
        }
        let mut run_state: RunState =
            serde_json::from_str(&load_run(&state.db, run.id).await?.state).unwrap_or_default();
        let at = run_state.joins.entry(join.id).or_default();
        if !at.arrived.contains(&link) {
            at.arrived.push(link);
        }
        let all_in = first.iter().all(|link| at.arrived.contains(link));
        let goes_on = if join.config["mode"].as_str() == Some("any") {
            !std::mem::replace(&mut at.fired, true)
        } else {
            all_in
        };
        if all_in {
            *at = JoinState::default();
        }
        sqlx::query("UPDATE runs SET state = ? WHERE id = ?")
            .bind(serde_json::to_string(&run_state).map_err(ApiError::internal)?)
            .bind(run.id)
            .execute(&state.db)
            .await?;
        Ok(goes_on)
    }

    /// Puts an agent step in the queue, unless the node has run all its rounds: then the run
    /// fails.
    async fn queue(&self, state: &AppState, run: &Run, node: &Node) -> Result<(), ApiError> {
        let rounds: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM run_steps WHERE run_id = ? AND node_id = ?")
                .bind(run.id)
                .bind(node.id)
                .fetch_one(&state.db)
                .await?;
        let max = node.config["max_rounds"].as_i64().unwrap_or(3);
        if rounds >= max {
            let reason = format!(
                "“{}” reached its limit of {max} round{}",
                node.name,
                if max == 1 { "" } else { "s" }
            );
            return self
                .end(state, run.id, "failed", &reason, Some(&reason))
                .await;
        }
        sqlx::query("INSERT INTO run_steps (run_id, node_id, name, round) VALUES (?, ?, ?, ?)")
            .bind(run.id)
            .bind(node.id)
            .bind(&node.name)
            .bind(rounds + 1)
            .execute(&state.db)
            .await?;
        Ok(())
    }

    /// Starts the queued steps that may start, in the order the module's docs give.
    async fn schedule(&self, state: &AppState) -> Result<(), ApiError> {
        let mut conn = state.db.acquire().await?;
        let limits = settings::load(&mut conn).await?;
        let queued: Vec<Queued> = sqlx::query_as(
            "SELECT s.id, s.run_id, s.node_id, s.name, s.status, s.session_id, r.task_id,
                 t.board_id, c.position AS column_position, t.position AS task_position,
                 r.in_flight
             FROM run_steps s JOIN runs r ON r.id = s.run_id
                 JOIN tasks t ON t.id = r.task_id JOIN columns c ON c.id = t.column_id
             WHERE s.status = 'queued' AND r.status = 'running'",
        )
        .fetch_all(&mut *conn)
        .await?;
        if queued.is_empty() {
            return Ok(());
        }
        // The tasks whose sessions run (or wait), one for each. Script steps don't count.
        let sessions: Vec<i64> = sqlx::query_scalar(
            "SELECT r.task_id FROM run_steps s JOIN runs r ON r.id = s.run_id
             WHERE s.status IN ('running', 'waiting') AND s.kind = 'agent'",
        )
        .fetch_all(&mut *conn)
        .await?;
        let flying: Vec<(i64, i64)> = sqlx::query_as(
            "SELECT DISTINCT t.board_id, r.task_id FROM runs r JOIN tasks t ON t.id = r.task_id
             WHERE r.status = 'running' AND r.in_flight",
        )
        .fetch_all(&mut *conn)
        .await?;
        let mut last: Option<i64> =
            sqlx::query_scalar("SELECT last_board FROM automations WHERE id = 1")
                .fetch_one(&mut *conn)
                .await?;
        drop(conn);

        let mut total = sessions.len() as i64;
        let mut on_task: HashMap<i64, i64> = HashMap::new();
        for task in sessions {
            *on_task.entry(task).or_default() += 1;
        }
        let mut in_flight: HashSet<i64> = flying.iter().map(|&(_, task)| task).collect();
        let mut on_board: HashMap<i64, i64> = HashMap::new();
        for (board, _) in flying {
            *on_board.entry(board).or_default() += 1;
        }
        let mut boards: BTreeMap<i64, Vec<Queued>> = BTreeMap::new();
        for step in queued {
            boards.entry(step.board_id).or_default().push(step);
        }

        loop {
            // The boards in turn, from the one after the last served, each its first step that
            // fits.
            let after = last.unwrap_or(i64::MIN);
            let turns = boards.range(after + 1..).chain(boards.range(..=after));
            let mut next = None;
            for (&board, steps) in turns {
                let flies = |step: &Queued| step.in_flight || in_flight.contains(&step.task_id);
                let mut order: Vec<&Queued> = steps.iter().collect();
                order.sort_by_key(|step| {
                    (
                        !flies(step),
                        -step.column_position,
                        step.task_position,
                        step.step.id,
                    )
                });
                let fits = |step: &&Queued| {
                    limits.allows_session(total, on_task.get(&step.task_id).copied().unwrap_or(0))
                        && (flies(step)
                            || limits.allows_task(on_board.get(&board).copied().unwrap_or(0)))
                };
                if let Some(step) = order.into_iter().find(fits) {
                    next = Some((board, step.step.id));
                    break;
                }
            }
            let Some((board, id)) = next else {
                return Ok(());
            };
            let steps = boards.get_mut(&board).expect("the board has steps");
            let at = steps.iter().position(|step| step.step.id == id);
            let step = steps.remove(at.expect("the step is the board's"));
            if in_flight.insert(step.task_id) {
                *on_board.entry(board).or_default() += 1;
            }
            total += 1;
            *on_task.entry(step.task_id).or_default() += 1;
            last = Some(board);
            sqlx::query("UPDATE automations SET last_board = ? WHERE id = 1")
                .bind(board)
                .execute(&state.db)
                .await?;
            sqlx::query("UPDATE runs SET in_flight = 1 WHERE id = ?")
                .bind(step.step.run_id)
                .execute(&state.db)
                .await?;
            let run = load_run(&state.db, step.step.run_id).await?;
            // Starting an earlier step may have ended its run.
            if run.status == "running" {
                self.start_step(state, &run, &step.step).await?;
            }
        }
    }

    async fn start_step(&self, state: &AppState, run: &Run, step: &Step) -> Result<(), ApiError> {
        let node = run.node(step.node_id)?;
        let token = new_token()?;
        let (title, text) = self.brief(state, run, step, &node, &token).await?;
        let model = node.config["model"].as_str().unwrap_or_default();
        let approvals = match node.config["approvals"].as_str() {
            Some("ask") => "normal",
            _ => "relaxed",
        };
        let started = self
            .agent
            .start(run.user_id, &title, &text, model, approvals)
            .await;
        let mut change = Change::begin(state, &run.user()).await?;
        let (status, summary, session) = match &started {
            Ok(started) => ("running", String::new(), Some(started.id)),
            Err(err) => ("failed", format!("couldn't start: {err}"), None),
        };
        sqlx::query(
            "UPDATE run_steps SET status = ?, summary = ?, agent = ?, session_id = ?, token = ?,
                 started_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now'),
                 ended_at = CASE WHEN ? THEN strftime('%Y-%m-%dT%H:%M:%fZ', 'now') END
             WHERE id = ?",
        )
        .bind(status)
        .bind(&summary)
        .bind(&self.agent.package)
        .bind(session)
        .bind(&token)
        .bind(session.is_none())
        .bind(step.id)
        .execute(change.conn())
        .await?;
        let (said, what) = match &started {
            Ok(started) => (
                format!("started “{}” (session {})", step.name, started.id),
                "started",
            ),
            Err(_) => (format!("couldn't start “{}”", step.name), "unstarted"),
        };
        record_step(&mut change, run, step, &said, json!({ "what": what })).await?;
        change.commit(state).await?;
        if let Err(err) = started {
            // The agent can't be reached, or has no model: no use going on.
            let reason = format!("couldn't start “{}”: {err}", step.name);
            self.end(state, run.id, "failed", &reason, Some(&reason))
                .await?;
        }
        Ok(())
    }

    /// The session's title, and its first message: the step's prompt, then where it stands,
    /// with the skill that says how to read the task and report.
    async fn brief(
        &self,
        state: &AppState,
        run: &Run,
        step: &Step,
        node: &Node,
        token: &str,
    ) -> Result<(String, String), ApiError> {
        let mut conn = state.db.acquire().await?;
        let task = tasks::find(&mut conn, run.task_id).await?;
        let column = boards::column(&mut conn, task.column_id).await?;
        let board = boards::find(&mut conn, task.board_id).await?;
        let earlier: Vec<(i64, String, String)> = sqlx::query_as(
            "SELECT session_id, name, status FROM run_steps
             WHERE run_id = ? AND id < ? AND session_id IS NOT NULL ORDER BY id",
        )
        .bind(run.id)
        .bind(step.id)
        .fetch_all(&mut *conn)
        .await?;
        let title: String = format!("#{} {} · {}", task.id, task.title, step.name)
            .chars()
            .take(MAX_TITLE)
            .collect();
        let mut text = String::new();
        let prompt = node.config["prompt"].as_str().unwrap_or_default().trim();
        if !prompt.is_empty() {
            text += prompt;
            text += "\n\n---\n\n";
        }
        text += &format!(
            "You're the step “{}” of an automation on the kanban, for task #{} “{}”, in {} on \
             the board “{}”. Read the skill `{}/{}` first: it says how to read the task and \
             the run, and how to report.\n\n- Kanban package: `{}`\n- Task: {}\n- Run: \
             {}\n- Step: {}\n- Step token: `{token}`\n",
            step.name,
            task.id,
            task.title,
            column.name,
            board.name,
            self.package,
            skills::STEP_SKILL,
            self.package,
            task.id,
            run.id,
            step.id,
        );
        if !earlier.is_empty() {
            let list: Vec<String> = earlier
                .iter()
                .map(|(id, name, status)| format!("{id} (“{name}”, {status})"))
                .collect();
            text += &format!("- Earlier steps' sessions: {}\n", list.join(", "));
        }
        Ok((title, text))
    }

    /// The agent reports how a step went, with its token; the run goes on along that output.
    pub async fn finish(
        &self,
        state: &AppState,
        step_id: i64,
        token: &str,
        success: bool,
        summary: &str,
    ) -> Result<String, ApiError> {
        let _lock = self.lock.lock().await;
        let result = self
            .finish_step(state, step_id, token, success, summary)
            .await;
        self.act(state).await;
        result
    }

    async fn finish_step(
        &self,
        state: &AppState,
        step_id: i64,
        token: &str,
        success: bool,
        summary: &str,
    ) -> Result<String, ApiError> {
        let row: Option<Reporting> = sqlx::query_as(
            "SELECT s.id, s.run_id, s.node_id, s.name, s.status, s.session_id, s.token,
                 r.status AS run_status
             FROM run_steps s JOIN runs r ON r.id = s.run_id WHERE s.id = ?",
        )
        .bind(step_id)
        .fetch_optional(&state.db)
        .await?;
        let Reporting {
            step,
            token: expected,
            run_status,
        } = row.ok_or(ApiError::NotFound)?;
        if !same(token.as_bytes(), expected.unwrap_or_default().as_bytes()) {
            return Err(ApiError::Forbidden(
                "that isn't the step's token: it's in the session's first message".into(),
            ));
        }
        if run_status != "running" || !matches!(step.status.as_str(), "running" | "waiting") {
            return Err(ApiError::Conflict(format!(
                "step {} isn't going on (it's {}, its run {run_status}), so there's nothing to \
                 report",
                step.id, step.status
            )));
        }
        let run = load_run(&state.db, step.run_id).await?;
        let status = self.complete(state, &run, &step, success, summary).await?;
        Ok(format!(
            "Reported: {status}. The automation goes on from here; you're done."
        ))
    }

    /// A step that's going on has ended: it's kept with its summary, and the run goes on along
    /// its output. Its status.
    async fn complete(
        &self,
        state: &AppState,
        run: &Run,
        step: &Step,
        success: bool,
        summary: &str,
    ) -> Result<&'static str, ApiError> {
        let status = if success { "succeeded" } else { "failed" };
        let summary: String = summary.trim().chars().take(MAX_SUMMARY).collect();
        let mut change = Change::begin(state, &run.user()).await?;
        sqlx::query(
            "UPDATE run_steps SET status = ?, summary = ?,
                 ended_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE id = ?",
        )
        .bind(status)
        .bind(&summary)
        .bind(step.id)
        .execute(change.conn())
        .await?;
        let said = format!("“{}” {}", step.name, status);
        record_step(&mut change, run, step, &said, json!({ "what": status })).await?;
        change.commit(state).await?;
        if let Some(session) = step.session_id
            && let Err(err) = self.agent.stop_subagents(run.user_id, session).await
        {
            tracing::warn!(session, %err, "couldn't stop a step's subagents");
        }
        let port = if success { "success" } else { "failure" };
        self.go_on(state, run, step.node_id, port).await?;
        self.settle(state, run.id).await?;
        Ok(status)
    }

    /// Starts a script step at once (see the module's docs): a run of its script for the run's
    /// user, with the params' placeholders filled in and the step's ids in its env.
    async fn run_script(&self, state: &AppState, run: &Run, node: &Node) -> Result<(), ApiError> {
        let rounds: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM run_steps WHERE run_id = ? AND node_id = ?")
                .bind(run.id)
                .bind(node.id)
                .fetch_one(&state.db)
                .await?;
        let step_id: i64 = sqlx::query_scalar(
            "INSERT INTO run_steps (run_id, node_id, name, round, kind, status, script_package,
                 started_at)
             VALUES (?, ?, ?, ?, 'script', 'running', ?, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
             RETURNING id",
        )
        .bind(run.id)
        .bind(node.id)
        .bind(&node.name)
        .bind(rounds + 1)
        .bind(&self.scripts.package)
        .fetch_one(&state.db)
        .await?;
        let step = Step {
            id: step_id,
            run_id: run.id,
            node_id: node.id,
            name: node.name.clone(),
            status: "running".into(),
            session_id: None,
        };
        let mut conn = state.db.acquire().await?;
        let task = tasks::find(&mut conn, run.task_id).await?;
        drop(conn);
        let fill = [
            ("{task.id}", task.id.to_string()),
            ("{task.title}", task.title.clone()),
            ("{board.id}", task.board_id.to_string()),
            ("{column.id}", task.column_id.to_string()),
            ("{run.id}", run.id.to_string()),
            ("{step.id}", step_id.to_string()),
        ];
        let params = fill_placeholders(&node.config["params"], &fill);
        let script = node.config["script"].as_str().unwrap_or_default();
        let started = self
            .scripts
            .start(
                run.user_id,
                StartRun {
                    script,
                    params: &params,
                    timeout_s: node.config["timeout_s"].as_i64(),
                    step_id,
                    env: vec![
                        ("KANBAN_TASK_ID", task.id.to_string()),
                        ("KANBAN_RUN_ID", run.id.to_string()),
                        ("KANBAN_STEP_ID", step_id.to_string()),
                    ],
                },
            )
            .await;
        let started = match started {
            Ok(started) => started,
            Err(err) => {
                let summary = format!("couldn't start the script “{script}”: {err}");
                self.complete(state, run, &step, false, &summary).await?;
                return Ok(());
            }
        };
        let mut change = Change::begin(state, &run.user()).await?;
        sqlx::query("UPDATE run_steps SET script_run_id = ? WHERE id = ?")
            .bind(started.id)
            .bind(step_id)
            .execute(change.conn())
            .await?;
        let said = format!("started “{}” (script run {})", step.name, started.id);
        let what = json!({ "what": "started" });
        record_step(&mut change, run, &step, &said, what).await?;
        change.commit(state).await?;
        // It may have failed already, e.g. its script.yml is broken.
        if started.ended() {
            self.script_ended(state, run, &step, &started).await?;
        }
        Ok(())
    }

    /// A script step's run has ended: the step goes on along its output, with the run as its
    /// report.
    async fn script_ended(
        &self,
        state: &AppState,
        run: &Run,
        step: &Step,
        script_run: &ScriptRun,
    ) -> Result<(), ApiError> {
        let success = script_run.status == "succeeded";
        self.complete(state, run, step, success, &script_report(script_run))
            .await?;
        Ok(())
    }

    /// Ends a run once nothing of it is going on any more: all its branches have ended.
    async fn settle(&self, state: &AppState, run_id: i64) -> Result<(), ApiError> {
        let run = load_run(&state.db, run_id).await?;
        if run.status != "running" {
            return Ok(());
        }
        let active: i64 = sqlx::query_scalar(concat!(
            "SELECT COUNT(*) FROM run_steps WHERE run_id = ? AND status IN ",
            active!()
        ))
        .bind(run_id)
        .fetch_one(&state.db)
        .await?;
        if active == 0 {
            self.end(state, run_id, "succeeded", "all its steps are done", None)
                .await?;
        }
        Ok(())
    }

    /// Ends a run that's going on: stops its steps (keeping their sessions), and flags the task
    /// with `flag` if given. A closed task's sessions go too.
    async fn end(
        &self,
        state: &AppState,
        run_id: i64,
        status: &str,
        reason: &str,
        flag: Option<&str>,
    ) -> Result<(), ApiError> {
        let run = load_run(&state.db, run_id).await?;
        if run.status != "running" {
            return Ok(());
        }
        let active: Vec<Step> = sqlx::query_as(concat!(
            "SELECT id, run_id, node_id, name, status, session_id FROM run_steps
             WHERE run_id = ? AND status IN ",
            active!()
        ))
        .bind(run_id)
        .fetch_all(&state.db)
        .await?;
        for step in &active {
            if let Some(session) = step.session_id
                && let Err(err) = self.agent.stop(run.user_id, session).await
            {
                tracing::warn!(session, %err, "couldn't stop an agent");
            }
        }
        let script_runs: Vec<i64> = sqlx::query_scalar(concat!(
            "SELECT script_run_id FROM run_steps
             WHERE run_id = ? AND script_run_id IS NOT NULL AND status IN ",
            active!()
        ))
        .bind(run_id)
        .fetch_all(&state.db)
        .await?;
        for script_run in script_runs {
            if let Err(err) = self.scripts.stop(run.user_id, script_run).await {
                tracing::warn!(script_run, %err, "couldn't stop a script's run");
            }
        }

        let mut change = Change::begin(state, &run.user()).await?;
        sqlx::query(concat!(
            "UPDATE run_steps SET status = 'stopped',
                 summary = CASE WHEN summary = '' THEN 'the run ended' ELSE summary END,
                 ended_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE run_id = ? AND status IN ",
            active!()
        ))
        .bind(run_id)
        .execute(change.conn())
        .await?;
        sqlx::query(
            "UPDATE runs SET status = ?, reason = ?,
                 ended_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE id = ?",
        )
        .bind(status)
        .bind(reason)
        .bind(run_id)
        .execute(change.conn())
        .await?;
        let task = tasks::find(change.conn(), run.task_id).await.ok();
        change
            .record(NewEvent {
                board_id: Some(task.as_ref().map_or(run.board_id, |task| task.board_id)),
                task_id: Some(run.task_id),
                kind: "run.ended",
                summary: format!("run {run_id} of #{} {status}: {reason}", run.task_id),
                data: json!({ "run_id": run_id, "status": status }),
            })
            .await?;
        if let (Some(flag), Some(task)) = (flag, &task) {
            sqlx::query("UPDATE tasks SET flag = ? WHERE id = ?")
                .bind(flag)
                .bind(task.id)
                .execute(change.conn())
                .await?;
            change
                .record(NewEvent {
                    board_id: Some(task.board_id),
                    task_id: Some(task.id),
                    kind: "task.flagged",
                    summary: format!("flagged #{} “{}”: {flag}", task.id, task.title),
                    data: json!({ "run_id": run_id, "flag": flag }),
                })
                .await?;
        }
        change.commit(state).await?;

        let closed = match &task {
            None => true,
            Some(task) => {
                let mut conn = state.db.acquire().await?;
                boards::column(&mut conn, task.column_id).await?.done
            }
        };
        if closed {
            self.remove_sessions(state, run.task_id).await?;
        }
        Ok(())
    }

    /// Deletes the sessions of the task's runs from the agent. The steps keep their ids. An event
    /// says so, for the pages that show one of them.
    async fn remove_sessions(&self, state: &AppState, task_id: i64) -> Result<(), ApiError> {
        let sessions: Vec<(i64, i64, i64, String)> = sqlx::query_as(
            "SELECT s.id, s.session_id, r.user_id, r.username
             FROM run_steps s JOIN runs r ON r.id = s.run_id
             WHERE r.task_id = ? AND s.session_id IS NOT NULL AND NOT s.session_removed",
        )
        .bind(task_id)
        .fetch_all(&state.db)
        .await?;
        let mut removed = None;
        for (step, session, user, username) in sessions {
            match self.agent.delete(user, session).await {
                Ok(()) => {
                    sqlx::query("UPDATE run_steps SET session_removed = 1 WHERE id = ?")
                        .bind(step)
                        .execute(&state.db)
                        .await?;
                    removed = Some(User::new(Some(user), username));
                }
                Err(err) => tracing::warn!(session, %err, "couldn't delete an agent's session"),
            }
        }
        let Some(user) = removed else {
            return Ok(());
        };
        let mut change = Change::begin(state, &user).await?;
        // A deleted task has no page to tell.
        if let Ok(task) = tasks::find(change.conn(), task_id).await {
            change
                .record(NewEvent {
                    board_id: Some(task.board_id),
                    task_id: Some(task_id),
                    kind: "run.sessions_removed",
                    summary: format!("deleted the automation sessions of #{task_id}"),
                    data: json!({}),
                })
                .await?;
            change.commit(state).await?;
        }
        Ok(())
    }

    /// After a board is deleted with its tasks: stops their runs and removes their sessions.
    async fn forget_missing_tasks(&self, state: &AppState) -> Result<(), ApiError> {
        let gone: Vec<i64> = sqlx::query_scalar(
            "SELECT DISTINCT r.task_id FROM runs r JOIN run_steps s ON s.run_id = r.id
             WHERE NOT EXISTS (SELECT 1 FROM tasks t WHERE t.id = r.task_id)
                 AND (r.status = 'running' OR (s.session_id IS NOT NULL AND NOT s.session_removed))",
        )
        .fetch_all(&state.db)
        .await?;
        for task in gone {
            self.leave(state, task, "the task was deleted").await?;
            self.remove_sessions(state, task).await?;
        }
        Ok(())
    }

    /// Checks on the steps going on: the agents' sessions, and the scripts' runs.
    pub async fn check_steps(&self, state: &AppState) {
        let _lock = self.lock.lock().await;
        if let Err(err) = self.check(state).await {
            tracing::error!(?err, "automations couldn't check on the agents");
        }
        if let Err(err) = self.check_scripts(state).await {
            tracing::error!(?err, "automations couldn't check on the scripts");
        }
        self.act(state).await;
    }

    /// Asks the scripts package about the runs of script steps going on: one that has ended
    /// finishes its step, and one the package doesn't know fails it.
    async fn check_scripts(&self, state: &AppState) -> Result<(), ApiError> {
        let steps: Vec<ScriptStep> = sqlx::query_as(
            "SELECT id, run_id, node_id, name, status, session_id, script_run_id FROM run_steps
             WHERE kind = 'script' AND status = 'running'",
        )
        .fetch_all(&state.db)
        .await?;
        for ScriptStep {
            step,
            script_run_id,
        } in steps
        {
            let run = load_run(&state.db, step.run_id).await?;
            // An earlier step may have ended the run.
            if run.status != "running" {
                continue;
            }
            // Starting it and keeping its run's id happen under the lock this holds too, so only
            // a restart in between leaves a step without one.
            let Some(script_run_id) = script_run_id else {
                let summary = "the kanban restarted while starting the script, so its run is lost";
                self.complete(state, &run, &step, false, summary).await?;
                continue;
            };
            match self.scripts.run(run.user_id, script_run_id).await {
                Ok(Some(script_run)) if script_run.ended() => {
                    self.script_ended(state, &run, &step, &script_run).await?;
                }
                Ok(Some(_)) => {}
                Ok(None) => {
                    let summary = format!(
                        "script run {script_run_id} is lost: {} says it doesn't exist",
                        self.scripts.package
                    );
                    self.complete(state, &run, &step, false, &summary).await?;
                }
                Err(err) => {
                    tracing::debug!(script_run_id, %err, "couldn't ask the scripts package");
                }
            }
        }
        Ok(())
    }

    async fn check(&self, state: &AppState) -> Result<(), ApiError> {
        let steps: Vec<Watched> = sqlx::query_as(
            "SELECT id, run_id, node_id, name, status, session_id, nudges, error_nudges,
                 (julianday('now') - julianday(stopped_at)) * 86400.0 AS stopped_for
             FROM run_steps
             WHERE status IN ('running', 'waiting') AND session_id IS NOT NULL",
        )
        .fetch_all(&state.db)
        .await?;
        for watched in steps {
            let step = &watched.step;
            let run = load_run(&state.db, step.run_id).await?;
            // An earlier step's watchdog may have ended the run.
            if run.status != "running" {
                continue;
            }
            let Some(session) = step.session_id else {
                continue;
            };
            let status = match self.agent.status(run.user_id, session).await {
                Ok(status) => status,
                Err(err) => {
                    tracing::debug!(session, %err, "couldn't ask the agent");
                    continue;
                }
            };
            let Some(status) = status else {
                let reason = format!("the session of “{}” was deleted", step.name);
                self.end(state, run.id, "stopped", &reason, None).await?;
                continue;
            };
            let (now, said) = match step.status.as_str() {
                "waiting" if status.running => {
                    ("running", format!("“{}” is working again", step.name))
                }
                "running" if !status.running => (
                    "waiting",
                    format!(
                        "“{}” stopped without reporting; it may wait for an answer",
                        step.name
                    ),
                ),
                "waiting" => {
                    // Seen stopping before the watchdog kept the time: it counts from now.
                    let stopped_for = match watched.stopped_for {
                        Some(seconds) => seconds,
                        None => {
                            sqlx::query(
                                "UPDATE run_steps
                                 SET stopped_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
                                 WHERE id = ?",
                            )
                            .bind(step.id)
                            .execute(&state.db)
                            .await?;
                            0.0
                        }
                    };
                    self.watchdog(state, &run, &watched, &status, stopped_for)
                        .await?;
                    continue;
                }
                _ => continue,
            };
            let mut change = Change::begin(state, &run.user()).await?;
            sqlx::query(
                "UPDATE run_steps SET status = ?,
                     stopped_at = CASE WHEN ? = 'waiting'
                         THEN strftime('%Y-%m-%dT%H:%M:%fZ', 'now') END
                 WHERE id = ? AND status IN ('running', 'waiting')",
            )
            .bind(now)
            .bind(now)
            .bind(step.id)
            .execute(change.conn())
            .await?;
            record_step(&mut change, &run, step, &said, json!({ "what": now })).await?;
            change.commit(state).await?;
            if now == "waiting" {
                self.watchdog(state, &run, &watched, &status, 0.0).await?;
            }
        }
        Ok(())
    }

    /// The watchdog, for a step whose session stopped without reporting `stopped_for` seconds
    /// ago: sends it a message to go on, by why it stopped, or fails the run once the step has
    /// had all its nudges (see the module's docs).
    async fn watchdog(
        &self,
        state: &AppState,
        run: &Run,
        watched: &Watched,
        status: &Status,
        stopped_for: f64,
    ) -> Result<(), ApiError> {
        let step = &watched.step;
        let (Some(session), Some(end)) = (step.session_id, status.last_end.as_deref()) else {
            return Ok(());
        };
        // A person answers an approval.
        if status.running || status.waiting {
            return Ok(());
        }
        let after = match end {
            "round_limit" | "end_turn" => 0.0,
            "error" => error_backoff(watched.error_nudges),
            // Someone stopped it on purpose.
            _ => return Ok(()),
        };
        let node = run.node(step.node_id)?;
        let max = node.config["max_nudges"].as_i64().unwrap_or(DEFAULT_NUDGES);
        if max <= 0 {
            return Ok(());
        }
        if watched.nudges >= max {
            let stops = watched.nudges + 1;
            let reason = format!("“{}” stopped {stops} times without reporting", step.name);
            return self
                .end(state, run.id, "failed", &reason, Some(&reason))
                .await;
        }
        if stopped_for < after {
            return Ok(());
        }
        let mut what = json!({ "what": "nudged", "stopped_on": end });
        let (text, said) = match end {
            "round_limit" => (
                GO_ON,
                format!(
                    "“{}” hit the round limit; the watchdog told it to go on",
                    step.name
                ),
            ),
            "error" => {
                let error: String = status
                    .last_error
                    .as_deref()
                    .unwrap_or("no message")
                    .chars()
                    .take(200)
                    .collect();
                what["error"] = json!(error);
                (
                    GO_ON,
                    format!(
                        "“{}” stopped on an error ({error}); the watchdog told it to go on after {}",
                        step.name,
                        duration(after)
                    ),
                )
            }
            _ => (
                NUDGE,
                format!(
                    "“{}” stopped without reporting; the watchdog asked it to finish and report",
                    step.name
                ),
            ),
        };
        // Not sent (e.g. someone wrote to it first, or the agent is away): not counted, and the
        // next check tries again.
        if let Err(err) = self.agent.message(run.user_id, session, text).await {
            tracing::warn!(session, %err, "the watchdog couldn't send its message");
            return Ok(());
        }
        let mut change = Change::begin(state, &run.user()).await?;
        sqlx::query(
            "UPDATE run_steps SET status = 'running', stopped_at = NULL, nudges = nudges + 1,
                 error_nudges = error_nudges + ?
             WHERE id = ? AND status = 'waiting'",
        )
        .bind(i64::from(end == "error"))
        .bind(step.id)
        .execute(change.conn())
        .await?;
        record_step(&mut change, run, step, &said, what).await?;
        change.commit(state).await
    }

    /// Stops a run by hand; its sessions stay.
    async fn stop_run(&self, state: &AppState, run_id: i64, user: &User) -> Result<(), ApiError> {
        let _lock = self.lock.lock().await;
        let run = load_run(&state.db, run_id).await?;
        if run.status != "running" {
            return Err(ApiError::Conflict("the run has ended already".into()));
        }
        self.end(
            state,
            run_id,
            "stopped",
            &format!("stopped by {}", user.name),
            None,
        )
        .await?;
        self.act(state).await;
        Ok(())
    }
}

/// Adds a run of a column's pipeline, for the user who makes the change. Its id.
async fn insert_run(
    change: &mut Change,
    task_id: i64,
    column: &boards::Column,
    pipeline: &Pipeline,
    user_id: i64,
    in_flight: bool,
) -> Result<i64, ApiError> {
    let username = change.actor.clone();
    let run_id = sqlx::query_scalar(
        "INSERT INTO runs (task_id, board_id, column_id, column_name, user_id, username,
             pipeline, in_flight)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(task_id)
    .bind(column.board_id)
    .bind(column.id)
    .bind(&column.name)
    .bind(user_id)
    .bind(username)
    .bind(serde_json::to_string(pipeline).map_err(ApiError::internal)?)
    .bind(in_flight)
    .fetch_one(change.conn())
    .await?;
    Ok(run_id)
}

async fn load_run(db: &sqlx::SqlitePool, id: i64) -> Result<Run, ApiError> {
    sqlx::query_as(
        "SELECT id, task_id, board_id, user_id, username, pipeline, state, status
         FROM runs WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(db)
    .await?
    .ok_or(ApiError::NotFound)
}

/// Records what happened to a step: `said` for people, and in the event's data `what` it was
/// (started, unstarted, succeeded, failed, waiting, running again or nudged) with its details.
async fn record_step(
    change: &mut Change,
    run: &Run,
    step: &Step,
    said: &str,
    mut what: Value,
) -> Result<(), ApiError> {
    let board: Option<i64> = sqlx::query_scalar("SELECT board_id FROM tasks WHERE id = ?")
        .bind(run.task_id)
        .fetch_optional(change.conn())
        .await?;
    what["run_id"] = json!(run.id);
    what["step_id"] = json!(step.id);
    what["step"] = json!(step.name);
    change
        .record(NewEvent {
            board_id: Some(board.unwrap_or(run.board_id)),
            task_id: Some(run.task_id),
            kind: "run.step",
            summary: format!("#{}: {said}", run.task_id),
            data: what,
        })
        .await
}

/// How long the watchdog waits after an error, when it told the session to go on `before` times
/// after one already.
fn error_backoff(before: i64) -> f64 {
    let at = usize::try_from(before).unwrap_or(0);
    ERROR_BACKOFF[at.min(ERROR_BACKOFF.len() - 1)]
}

/// A wait as people say it: "30 s", "2 min".
fn duration(seconds: f64) -> String {
    if seconds >= 60.0 {
        format!("{} min", (seconds / 60.0).round())
    } else {
        format!("{} s", seconds.round())
    }
}

/// The params with the placeholders in their strings filled in, at any depth.
fn fill_placeholders(value: &serde_json::Value, fill: &[(&str, String)]) -> serde_json::Value {
    match value {
        Value::String(text) => Value::String(
            fill.iter()
                .fold(text.clone(), |text, (name, with)| text.replace(name, with)),
        ),
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| fill_placeholders(item, fill))
                .collect(),
        ),
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, item)| (key.clone(), fill_placeholders(item, fill)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// A script step's report: how its run ended, and the end of its output.
fn script_report(run: &ScriptRun) -> String {
    let mut report = format!("Script run {} {}", run.id, run.status.replace('_', " "));
    if let Some(code) = run.exit_code {
        report += &format!(", exit code {code}");
    }
    if let Some(error) = run.error.as_deref().filter(|error| !error.is_empty()) {
        report += &format!(": {error}");
    }
    let output = run.output.as_deref().unwrap_or_default().trim_end();
    if !output.is_empty() {
        let mut start = output.len().saturating_sub(SCRIPT_OUTPUT);
        while !output.is_char_boundary(start) {
            start += 1;
        }
        let cut = if start > 0 { "…" } else { "" };
        report += &format!("\n\nOutput:\n{cut}{}", &output[start..]);
    }
    report
}

fn name_of(pipeline: &Pipeline, id: i64) -> String {
    pipeline
        .nodes
        .iter()
        .find(|node| node.id == id)
        .map_or_else(|| format!("node {id}"), |node| node.name.clone())
}

/// The nodes reachable from the start without passing `except`.
fn reachable_without(pipeline: &Pipeline, except: i64) -> HashSet<i64> {
    let mut seen = HashSet::new();
    let mut next: Vec<i64> = pipeline
        .nodes
        .iter()
        .filter(|node| node.kind == "start")
        .map(|node| node.id)
        .collect();
    while let Some(node) = next.pop() {
        if node == except || !seen.insert(node) {
            continue;
        }
        next.extend(
            pipeline
                .edges
                .iter()
                .filter(|e| e.from == node)
                .map(|e| e.to),
        );
    }
    seen
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/tasks/{id}/runs", get(of_task).post(run_again))
        .route("/runs/{id}", get(one))
        .route("/runs/{id}/stop", post(stop))
        .route("/steps/{id}/finish", post(finish))
        .route("/tasks/{id}/flag", delete(clear_flag))
        .route("/scripts", get(scripts_to_pick))
}

/// The scripts a script step can run, for the pipeline editor's picker: the scripts package's
/// list as the user sees it. `available` is false when the package isn't there (or can't be
/// reached), and the editor takes a script's name as text then.
#[derive(Serialize)]
struct ScriptsToPick {
    package: String,
    available: bool,
    scripts: Vec<ScriptToPick>,
    /// What the params' strings may say, filled in as the step starts.
    placeholders: &'static [&'static str],
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Serialize)]
struct ScriptToPick {
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    /// What's wrong with it; it can't run until that's fixed.
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    timeout_s: Option<i64>,
}

async fn scripts_to_pick(
    user: User,
    State(state): State<AppState>,
) -> Result<Json<ScriptsToPick>, ApiError> {
    let scripts = &state.automations.scripts;
    let listed = match user.id {
        Some(id) => scripts.list(id).await,
        None => Err("only a user can list the scripts".into()),
    };
    let text = |script: &serde_json::Value, key: &str| script[key].as_str().map(str::to_owned);
    let (available, list, error) = match listed {
        Ok(Some(list)) => (true, list, None),
        Ok(None) => (false, Vec::new(), None),
        Err(err) => (false, Vec::new(), Some(err)),
    };
    Ok(Json(ScriptsToPick {
        package: scripts.package.clone(),
        available,
        scripts: list
            .iter()
            .filter_map(|script| {
                Some(ScriptToPick {
                    name: text(script, "name")?,
                    description: text(script, "description"),
                    error: text(script, "error"),
                    timeout_s: script["timeout_s"].as_i64(),
                })
            })
            .collect(),
        placeholders: pipelines::PLACEHOLDERS,
        error,
    }))
}

/// The task's runs, newest first, with their steps.
pub async fn runs_of_task(
    conn: &mut SqliteConnection,
    task_id: i64,
) -> Result<Vec<RunView>, ApiError> {
    let mut runs: Vec<RunView> = sqlx::query_as(
        "SELECT id, task_id, column_id, column_name, username, status, reason, started_at,
             ended_at
         FROM runs WHERE task_id = ? ORDER BY id DESC",
    )
    .bind(task_id)
    .fetch_all(&mut *conn)
    .await?;
    let steps: Vec<StepView> = sqlx::query_as(
        "SELECT s.id, s.run_id, s.node_id, s.name, s.round, s.kind, s.status, s.agent,
             s.session_id, s.session_removed, s.script_package, s.script_run_id, s.summary,
             s.nudges, s.created_at, s.started_at, s.ended_at
         FROM run_steps s JOIN runs r ON r.id = s.run_id
         WHERE r.task_id = ? ORDER BY s.id",
    )
    .bind(task_id)
    .fetch_all(&mut *conn)
    .await?;
    for step in steps {
        if let Some(run) = runs.iter_mut().find(|run| run.id == step.run_id) {
            run.steps.push(step);
        }
    }
    Ok(runs)
}

/// One run, by id, with the pipeline it follows.
pub async fn run_view(conn: &mut SqliteConnection, id: i64) -> Result<RunView, ApiError> {
    let (task, pipeline): (i64, String) =
        sqlx::query_as("SELECT task_id, pipeline FROM runs WHERE id = ?")
            .bind(id)
            .fetch_optional(&mut *conn)
            .await?
            .ok_or(ApiError::NotFound)?;
    let mut run = runs_of_task(conn, task)
        .await?
        .into_iter()
        .find(|run| run.id == id)
        .ok_or(ApiError::NotFound)?;
    let mut pipeline: Pipeline = serde_json::from_str(&pipeline).map_err(ApiError::internal)?;
    pipelines::name_targets(conn, &mut pipeline).await?;
    run.pipeline = Some(pipeline);
    Ok(run)
}

async fn of_task(
    _: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Vec<RunView>>, ApiError> {
    let mut conn = state.db.acquire().await?;
    Ok(Json(runs_of_task(&mut conn, id).await?))
}

async fn run_again(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<(StatusCode, Json<RunView>), ApiError> {
    // In a task of its own: a caller that goes away (a reloaded page) would drop it halfway, and
    // leave a run that nothing sets off.
    let started = tokio::spawn({
        let state = state.clone();
        async move { state.automations.run_again(&state, id, &user).await }
    });
    let run = started.await.map_err(ApiError::internal)??;
    let mut conn = state.db.acquire().await?;
    Ok((StatusCode::CREATED, Json(run_view(&mut conn, run).await?)))
}

async fn one(
    _: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<RunView>, ApiError> {
    let mut conn = state.db.acquire().await?;
    Ok(Json(run_view(&mut conn, id).await?))
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Outcome {
    Success,
    Failure,
}

#[derive(Deserialize)]
struct Report {
    token: String,
    outcome: Outcome,
    #[serde(default)]
    summary: String,
}

#[derive(Serialize)]
struct Reported {
    message: String,
}

/// An agent session reports how its step went. The step's token, which only its session was
/// told, is what lets it: the caller is the package the call came from (for a VM, its
/// environment provider).
async fn finish(
    _: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(report): Json<Report>,
) -> Result<Json<Reported>, ApiError> {
    let success = matches!(report.outcome, Outcome::Success);
    let message = state
        .automations
        .finish(&state, id, &report.token, success, &report.summary)
        .await?;
    Ok(Json(Reported { message }))
}

async fn stop(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    state.automations.stop_run(&state, id, &user).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn clear_flag(
    user: User,
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let mut change = Change::begin(&state, &user).await?;
    let task = tasks::find(change.conn(), id).await?;
    if task.flag.is_none() {
        return Ok(StatusCode::NO_CONTENT);
    }
    sqlx::query("UPDATE tasks SET flag = NULL WHERE id = ?")
        .bind(id)
        .execute(change.conn())
        .await?;
    change
        .record(NewEvent {
            board_id: Some(task.board_id),
            task_id: Some(id),
            kind: "task.unflagged",
            summary: format!("cleared the flag of #{id} “{}”", task.title),
            data: json!({}),
        })
        .await?;
    change.commit(&state).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The pipeline's start node, if it leads anywhere: only then does entering its column start a run.
fn start_node(pipeline: &Pipeline) -> Option<&Node> {
    let start = pipeline.nodes.iter().find(|node| node.kind == "start")?;
    pipeline
        .edges
        .iter()
        .any(|edge| edge.from == start.id)
        .then_some(start)
}

/// Called as a task is created in or moved into a column, in the same change: when the change
/// has no user (a package acting as itself, e.g. `curl` from a VM with its package key) and the
/// column's pipeline would start a run, no run can start, since its steps are sessions of a user.
/// So the task is flagged, saying why, in the same transaction: the caller's answer shows the
/// flag, and a user's later move out and back (which clears it) can't be overtaken by it.
pub async fn flag_userless(
    change: &mut Change,
    task: &tasks::Task,
    column_id: i64,
) -> Result<(), ApiError> {
    if change.actor_id().is_some() {
        return Ok(());
    }
    let pipeline = pipelines::of_column(change.conn(), column_id).await?;
    if start_node(&pipeline).is_none() {
        return Ok(());
    }
    let actor = change.actor.clone();
    tracing::warn!(
        task = task.id,
        actor = %actor,
        "a move without a user entered a pipeline's column: its automation didn't start"
    );
    let flag = format!(
        "Automation didn't start: the move had no user (moved by {actor}). Start it in the \
         task's Execution tab."
    );
    sqlx::query("UPDATE tasks SET flag = ? WHERE id = ?")
        .bind(&flag)
        .bind(task.id)
        .execute(change.conn())
        .await?;
    change
        .record(NewEvent {
            board_id: Some(task.board_id),
            task_id: Some(task.id),
            kind: "task.flagged",
            summary: format!("flagged #{} “{}”: {flag}", task.id, task.title),
            data: json!({ "flag": flag, "reason": "no_user" }),
        })
        .await
}

#[cfg(test)]
mod queue_tests;

#[cfg(test)]
mod script_tests;

#[cfg(test)]
mod watchdog_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipelines::Edge;

    fn node(id: i64, kind: &str) -> Node {
        Node {
            id,
            kind: kind.into(),
            name: format!("n{id}"),
            x: 0.0,
            y: 0.0,
            config: json!({}),
            target_column_id: None,
            target_column_name: None,
        }
    }

    fn edge(from: i64, to: i64) -> Edge {
        Edge {
            from,
            port: "next".into(),
            to,
        }
    }

    #[test]
    fn a_join_tells_first_links_from_loops() {
        // start 1 → impl 2 → join 3 → check 4 → fixer 5 → join 3.
        let pipeline = Pipeline {
            column_id: 1,
            nodes: vec![
                node(1, "start"),
                node(2, "agent"),
                node(3, "join"),
                node(4, "agent"),
                node(5, "agent"),
            ],
            edges: vec![edge(1, 2), edge(2, 3), edge(3, 4), edge(4, 5), edge(5, 3)],
            updated_at: None,
        };
        let before = reachable_without(&pipeline, 3);
        assert_eq!(before, HashSet::from([1, 2]));
    }
}
