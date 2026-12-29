# Kanban pipelines and runs

Each column of a board can have a **pipeline**: a graph of nodes that runs when a task enters the
column. Each run is kept with its steps. Use the API with the `brx_request` tool as in the
`{{package}}/boards` skill (`$K` stands for `/api`).

A run's steps are agent sessions or script runs of a user: the user the move or create that started it was made
for, and a pipeline's own move goes on as its run's user. A move without a user (a package's key,
e.g. `curl` from a VM) starts no run and flags the task instead, even when the task ran before.
`POST $K/tasks/<id>/runs` starts one without a move (see "Acting on runs").

## Reading a pipeline

`GET $K/boards/<board>/pipelines` returns one pipeline per column, in column order:
`{column_id, nodes, edges, updated_at}`. `updated_at` is null for a pipeline that was never
saved. Edges are `{from, port, to}`, with node ids.

## The nodes

| kind | outputs | config (defaults) |
|---|---|---|
| `start` | `next` | Exactly one per pipeline. Nothing links into it. |
| `agent` | `success`, `failure` | `prompt`, `model` (`""`), `approvals` (`relaxed`), `max_rounds` (3, 1–20), `max_nudges` (3, 0–10), `color` (`accent`), `icon` (`bot`). It needs a `name`. |
| `script` | `success`, `failure` | `script` (required), `params` (`{}`), `timeout_s` (null, 1–3600), `color` (`accent`), `icon` (`terminal`). Its `name` defaults to the script's. |
| `join` | `next` | `mode`: `all` (default) or `any`. |
| `move` | none | `outcome`: `success` (default) or `failure`. `target_column_id` is a column on the same board, not this one. |
| `fail` | none | Flags the task where it is. |

- **agent:** a step that runs as an agent session. The session gets the `prompt`, plus a brief
  that points it to the `{{package}}/automation-step` skill, and reports success or failure.
  - `model` is a model's id or name; empty means the user's last-used model.
  - `approvals: "ask"` makes the session ask the user before risky calls, as usual. `relaxed`
    doesn't.
- **max_rounds** is a hard limit on how often one step can run within a run. Going past it fails
  the run and flags the task. The agent is never told about it.
- **max_nudges** is how often the watchdog may nudge a step whose session stopped without
  reporting: after the round limit it sends `go on` at once, after an error `go on` after a
  backoff (30 s, 2 min, 10 min), and after the agent ended its turn a message asking it to finish
  and report. A session waiting for an approval, or stopped by someone, is left alone. The next
  stop past the limit fails the run and flags the task. `0` turns the watchdog off: the step just
  waits.
- **join:** where several links meet. A node other than a join takes only one incoming link, so
  several links must go through a join.
  - `all` waits for every link that can arrive first.
  - `any` goes on at the first.
  - A link coming back round a loop through the join (e.g. fixer → check) always makes it go on.
- **move:** ends the run and moves the task, which starts the target column's pipeline.
- **fail:** ends the run and flags the task. Ending the run either way stops its other branches.
- **Unlinked outputs:** a `success` that leads nowhere ends that branch, and the run succeeds
  once all its branches have ended. A `failure` that leads nowhere fails the run and flags the
  task.
- An output linked to several nodes goes on to all of them at once.
- A loop must have an agent step in it: script steps have no round limit, so a loop of joins and
  scripts only is refused.

## Script steps

A `script` node runs a script of the scripts package (`GET $K/scripts` lists them as the run's
user would see them, with the placeholders) instead of an agent session.

- **Start:** as soon as the run reaches it, for the run's user (the script's `BRX_USER_ID`), with
  the run's `source` `kanban` and `source_ref` the step's id. Script steps don't wait in the queue
  and don't count against the agent limits.
- **Params:** `params` is the script's params object. Its strings may say `{task.id}`,
  `{task.title}`, `{board.id}`, `{column.id}`, `{run.id}` and `{step.id}`, filled in as the step
  starts, e.g. `{"branch": "task-{task.id}"}`. The script also gets `KANBAN_TASK_ID`,
  `KANBAN_RUN_ID` and `KANBAN_STEP_ID` in its environment.
- **timeout_s** overrides the script's own timeout; null keeps it.
- **Outcome:** exit 0 goes on along `success`. Anything else goes along `failure`: a non-zero
  exit, a timeout, a stop, a script that couldn't start or is missing, or a run the scripts
  package lost.
- **Report:** the step's `summary` is the run's status, exit code and the last 4 KB of output.
  The step has `kind` `script`, `script_package` and `script_run_id` (no session), and the task
  page links to the run on the scripts page.
- Stopping the run, or the task leaving the column, stops the script's run.

## Saving a pipeline

`PUT $K/columns/<column>/pipeline` replaces the column's whole pipeline:

```json
{
  "nodes": [
    {"key": "start", "kind": "start", "x": 0, "y": 0},
    {"key": "impl", "kind": "agent", "name": "Implement", "x": 250, "y": 0,
     "config": {"prompt": "Implement the task.", "max_rounds": 2}},
    {"key": "j", "kind": "join", "x": 450, "y": 0, "config": {"mode": "any"}},
    {"key": "check", "kind": "agent", "name": "Review", "x": 600, "y": 0,
     "config": {"prompt": "Review the change.", "max_rounds": 3}},
    {"key": "fix", "kind": "agent", "name": "Fix", "x": 600, "y": 180,
     "config": {"prompt": "Fix what the review found."}},
    {"key": "done", "kind": "move", "x": 850, "y": 0, "target_column_id": 12}
  ],
  "edges": [
    {"from": "start", "port": "next", "to": "impl"},
    {"from": "impl", "port": "success", "to": "j"},
    {"from": "fix", "port": "success", "to": "j"},
    {"from": "j", "port": "next", "to": "check"},
    {"from": "check", "port": "success", "to": "done"},
    {"from": "check", "port": "failure", "to": "fix"}
  ]
}
```

- **Keys:** `key` names a node for the edges. To keep a saved node, send its `id` and use the id
  as text for its key, e.g. `{"id": 191, "key": "191", ...}`. A saved node left out is deleted.
  To change one node, GET the pipeline, edit it, and PUT all of it back.
- **x and y** are where the node sits on the editor's canvas. Lay the nodes out left to right,
  about 200–250 apart, so the graph is readable in the page.
- **Clearing:** `{"nodes": [], "edges": []}` removes the pipeline.
- **Answer:** the saved pipeline with the new ids, or a 400 that says what's wrong.
- **Limits:** at most 50 nodes, 200 edges and 20,000 characters per prompt.
- Saving doesn't change runs that are going on: each run keeps the copy it started with.
- Don't test on the team's boards. Make a board for it (see the `boards` skill), because moving
  a task into a column with a pipeline really starts agent sessions.

## Reading runs: why did it fail?

- `GET $K/tasks/<task>/runs` lists the task's runs, newest first. `GET $K/runs/<run>` returns
  one run, with its `pipeline`.
- **A run has:** `status` (`running`, `succeeded`, `failed` or `stopped`), a `reason`, the
  `column_name` it started in, the `username` whose sessions it uses, and `steps`.
- **Each step has:** `name`, `round` (which time this step ran in the run), `status` (`queued`,
  `running`, `waiting`, `succeeded`, `failed` or `stopped`), `kind` (`agent` or `script`),
  `session_id`, `session_removed`, a script step's `script_package` and `script_run_id`, and the
  `summary` (the agent's report, or the script run's status, exit code and output).
- **A run's `pipeline`** is the copy it started with (`nodes` and `edges` as above), whatever became
  of the column's since. A step's `node_id` is its node's `id`, and move nodes also have
  `target_column_name`, what their column was called. The list of runs leaves it out, as the
  prompts make it big.
- The task's `flag` (in `GET $K/tasks/<id>`) says why its last run failed.

How to read a run:
1. Look at the run's `reason`. "… reached its limit of N rounds" means a loop never passed, so
   look at the summaries of the failing step's rounds. "couldn't start …" means the agent had no
   model or couldn't be reached.
2. Read the steps in order. A step `waiting` stopped without reporting, usually because its
   session asked the user something. It goes on once someone answers in that session.
3. A script step's run is at `/api/runs/<script_run_id>` of its `script_package`, with all of
   its output. Read an agent step's session with `sessions_read` and its `session_id`, unless `session_removed` is
   true (closing the task deletes its sessions).
4. A step that's `queued` is waiting for the agent limits (`GET $K/settings`): a free session
   in total or for its task, or, if its task isn't in flight yet, its turn among the board's
   tasks (`max_agents_per_board` tasks at once, the others wait until one is done; see the
   `{{package}}/boards` skill's API reference).

**Acting on runs:**
- `POST $K/runs/<run>/stop` stops a run and keeps its sessions.
- Moving the task out of the column also stops its runs.
- `DELETE $K/tasks/<id>/flag` clears a flag; moving the task clears it too.
- `POST $K/tasks/<id>/runs` (no body) runs the pipeline of the column the task is in again, as if
  the task had just entered: a new run from the beginning, for the user the call is made for, with
  the pipeline as it is now. It waits in the board's line, clears the task's flag, and doesn't move
  the task. The steps can do things a second time, such as deploying: ask the user first unless
  they asked for it. It can't go on from the step that failed.
  - It answers 201 with the new run, like `GET $K/runs/<run>`.
  - It's refused with 409 while a run of the task is going on, and with 400 when the column has no
    pipeline or the call has no user (`curl` from a VM).
