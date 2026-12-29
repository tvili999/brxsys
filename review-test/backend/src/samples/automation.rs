//! A usual merge request.

use brxsys_review_provider_api::File;

use crate::diff::{added, changed, hunk};

pub fn files() -> Vec<File> {
    vec![
        added("migrations/0012_runs.sql", RUNS_SQL),
        changed(
            "src/api/runs.rs",
            hunk(14, 14, "pub fn router() -> Router {", API),
        ),
        changed("src/board.rs", hunk(41, 41, "impl Board {", BOARD)),
        added("src/pipeline.rs", PIPELINE),
        changed(
            "src/runner.rs",
            hunk(80, 80, "impl Runner {", RUNNER) + &hunk(131, 138, "impl Runner {", RUNNER_END),
        ),
        changed(
            "tests/kanban-test.mjs",
            hunk(201, 201, "await step('moves a card', async () => {", TEST),
        ),
    ]
}

const RUNS_SQL: &str = "\
-- What a card's stage started.
CREATE TABLE runs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    card_id INTEGER NOT NULL REFERENCES cards (id) ON DELETE CASCADE,
    pipeline_id INTEGER NOT NULL REFERENCES pipelines (id),
    state TEXT NOT NULL DEFAULT 'running',
    started_at TEXT NOT NULL,
    ended_at TEXT
);

CREATE INDEX runs_card ON runs (card_id, started_at);
";

const API: &str = r#"     Router::new()
         .route("/runs", get(list))
-        .route("/runs/{id}", get(one))
+        .route("/runs/{id}", get(one).delete(stop))
+        .route("/runs/{id}/steps", get(steps))
 }
 
-async fn one(Path(id): Path<RunId>) -> Json<Run> {
-    Json(load(id).await)
+async fn one(Path(id): Path<RunId>) -> Result<Json<Run>> {
+    Ok(Json(load(id).await?))
+}
+
+async fn stop(Path(id): Path<RunId>) -> Result<StatusCode> {
+    load(id).await?.stop().await?;
+    Ok(StatusCode::NO_CONTENT)
 }
"#;

const BOARD: &str = "     pub async fn move_card(&self, card: CardId, to: ColumnId) -> Result<()> {
         let task = self.tasks.of(card).await?;
-        self.cards.set_column(card, to).await
+        self.cards.set_column(card, to).await?;
+        self.runner.on_card_moved(&task, to).await
     }
 
";

const PIPELINE: &str = "\
use crate::{board::ColumnId, step::Step};

/// What a column does with the cards that enter it.
pub struct Pipeline {
    pub id: PipelineId,
    pub column: ColumnId,
    steps: Vec<Step>,
}

impl Pipeline {
    /// The steps that wait for no other one.
    pub fn first_steps(&self) -> impl Iterator<Item = &Step> {
        self.steps.iter().filter(|step| step.after.is_empty())
    }

    pub fn next_steps(&self, done: StepId) -> impl Iterator<Item = &Step> {
        self.steps.iter().filter(move |step| step.after.contains(&done))
    }
}
";

const RUNNER: &str =
    "     pub async fn on_card_moved(&self, task: &Task, to: ColumnId) -> Result<()> {
         self.stop_runs(task.id).await?;
-        let card = load_card(&task.card_id)?;
-        self.notify(card).await
+        let Some(pipeline) = self.pipelines.for_column(to).await? else {
+            return Ok(());
+        };
+        let run = Run::start(task, &pipeline).await?;
+        for step in pipeline.first_steps() {
+            self.queue(run.id, step.id).await?;
+        }
+        self.board.set_card_run(task.card_id, run.id).await
     }
 
     async fn stop_runs(&self, task: TaskId) -> Result<()> {
";

const RUNNER_END: &str = "         }
         Ok(())
     }
+
+    async fn queue(&self, run: RunId, step: StepId) -> Result<()> {
+        self.queue.push(Job { run, step }).await
+    }
 }
";

const TEST: &str = " });
 
+await step('a card entering a column starts its pipeline', async () => {
+  await drag(card('#34'), column('In progress'));
+  await expect(card('#34').run).toHaveText('2 steps working');
+  await page.reload();
+  await expect(card('#34').run).toHaveText('2 steps working');
+});
 
 await step('archives a card', async () => {
";
