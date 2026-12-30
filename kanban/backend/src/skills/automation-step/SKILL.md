# Being a step of a kanban automation

The kanban started this session as one step of a task's automation. Your first message has the
step's prompt, then a brief: the kanban package, the task, the run, the step, the **step token**
and the earlier steps' sessions. The automation waits until you report how the step went.

## Reading what you need

Use the `brx_request` tool, with `package` set to the kanban package from the brief:

- `GET /api/tasks/<task>`: the task, its comments, subtasks and flag.
- `GET /api/runs/<run>`: the run so far: steps, rounds, summaries.

- Read the task first: its description and comments are what the work is about.
- **The run** shows whether you're in a loop: the same step in round 2 or 3, with earlier
  summaries saying what went wrong. Don't repeat what already failed.
- **Earlier steps' sessions:** read them with `sessions_read` and the session id, when a summary
  isn't enough, e.g. to see what a reviewer actually objected to.
- Everything else (other tasks, comments, files) is in the `{{package}}/boards` skill.

## Doing the step

Do what the prompt says. Don't move the task yourself unless the prompt tells you to: the pipeline
moves it after you report. When the prompt tells you to move it, use `brx_request`, not `curl` from
a VM: a move without a user starts no run and flags the task. If you need a decision from a person,
report failure and say in the summary what's needed: the task gets flagged with it, and someone
answers. A step that stops without reporting gets a message from the kanban's watchdog asking it to
go on or to finish and report.

## Reporting: once, at the end

Wait for the subagents you started before you report: reporting stops those still running, and you
can't start more after it.

`brx_request` with `POST /api/steps/<step>/finish` and the body:

```json
{"token": "<step token>", "outcome": "success", "summary": "..."}
```

- **outcome:** `success` when the step's goal is met, `failure` when it isn't. For a check,
  failure means the check didn't pass; that's a normal result, not an error. The pipeline goes
  on along that output.
- **summary:** a few sentences on what you did and found, for the next steps and the people on
  the board. Make it concrete: what changed, where, and what's still wrong.
- **Answers:**
  - 200: the step is reported, and you're done. Don't do more work for the step after this.
  - 403: the token is wrong. Copy it exactly from the brief.
  - 409: the step or its run isn't going on any more, e.g. someone stopped it or moved the task.
    Tell the user, and don't report again.
- Use the token only in this call. Don't show it in your replies or write it anywhere else.
