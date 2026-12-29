# Writing and scheduling scripts

A script is a folder `/shared/scripts/<name>/` in the shared folder with a `script.yml` and the
files it needs. Each run is a fresh Docker container of its own, started by the `{{package}}`
package. Write and edit the files with your shared-folder tools; check, run and schedule them
through the package's HTTP API, at `/pkg/{{package}}/api/...`:

- **From the agent:** the `brx_request` tool, with `package` `{{package}}`, the `method`, the
  `path` from the table below (e.g. `/api/scripts`) and a JSON `body` where it takes one. It acts
  as the user you're working for: runs and schedules are theirs, with their name.
- **From a VM or a script:** `curl -H "Authorization: Bearer $BRX_API_KEY"
  "$BRX_URL/pkg/{{package}}/api/..."` (`-H 'Content-Type: application/json' -d '{...}'` for a
  body). This acts as the calling package (for a VM the one that provides it, e.g.
  `environment-incus`), not as the user: its runs have no `BRX_USER_ID`, so they
  can't act for the user (see "Acting as the user"), and its schedules run as that package.
  Use `brx_request` when the run should be the user's.

## The API

Errors answer `{"error": "why"}` with 400 (bad input, e.g. params the schema refuses, a bad cron
expression), 404 (no such script to run, run or schedule) or 409 (stopping a run that has ended).

| Call | Body | Answer |
|---|---|---|
| `GET /api/scripts` | | The scripts: `name`, `description`, `image` or `build`, `command`, `parameters` (JSON Schema), `timeout_s`, `last_run`, `next_run_at`; a broken one has just its `error`. |
| `POST /api/scripts/<name>/runs` | `{"params"?: {...}, "wait_s"?: 0-60}` | 201 and the run. With `wait_s` (0 by default, 60 at most) it answers when the run ends or the time is up; if it's still `queued` or `running` then, poll `GET /api/runs/<id>`. |
| `GET /api/runs?script=<name>&limit=<n>` | | The latest runs, newest first, without output (`limit` 50 by default, 1 to 500; `script` optional). |
| `GET /api/runs/<id>` | | One run with its `output` (the live output while it's going on). |
| `POST /api/runs/<id>/stop` | | Stops a queued or running run, waits up to 15 s for it to end, answers the run. |
| `GET /api/schedules` | | Every schedule, with `next_run_at`, `last_run` and `last_skipped_at`. |
| `POST /api/schedules` | `{"script", "cron", "timezone"?, "params"?, "enabled"?, "note"?}` | 201 and the schedule. |
| `GET /api/schedules/<id>` | | One schedule. |
| `PATCH /api/schedules/<id>` | any of `script`, `cron`, `timezone`, `params`, `enabled`, `note` | The schedule, changed. |
| `DELETE /api/schedules/<id>` | | 204; its runs stay. |

A run has `id`, `script`, `status` (`queued`, `running`, `succeeded`, `failed`, `timed_out`,
`stopped`), `params`, `exit_code`, `error`, `output`, `output_truncated`, `user_id`, `username`,
`source`, `created_at`, `started_at`, `ended_at`. The `output` is the end of it, up to 1 MB:
`brx_request` cuts long answers short, so make a script print little, and from a VM or a script
read just its end with `... | jq -r .output | tail -c 20000`.

## The folder

```
/shared/scripts/hello/
  script.yml     # required
  main.py        # whatever the script needs
  Dockerfile     # only with `build:`
```

The name is the folder's: lowercase `a-z`, `0-9` and `-`, at most 64 characters. Nothing is
stored elsewhere: the folder is read at every run, so an edit counts at once. A folder without a
valid `script.yml` shows up in `GET /api/scripts` with its error and can't run.

## script.yml

```yaml
description: Says hello to someone     # optional, for people and for you in the list
image: python:3.12-slim                # an image to pull...
# build: Dockerfile                    # ...or a Dockerfile in the folder to build (not both)
command: ["python", "main.py"]         # a list (run as is), or a string (run with sh -c)
parameters:                            # optional: JSON Schema of the params object
  type: object
  properties:
    who: {type: string}
  required: [who]
timeout_s: 300                         # optional: 300 by default, 1 to 3600
env:                                   # optional: extra env vars (strings, numbers, booleans)
  LOG_LEVEL: info
```

Unknown fields are refused. Only YAML 1.2 booleans count (`true`/`false`; `on`, `off`, `y`, `n`
stay strings).

**How it runs.** `command` is the whole command line: the image's own entrypoint is ignored. The
working directory is the script's folder, `/shared/scripts/<name>`, so relative paths reach its
files. It runs as uid 1000 (not root), with `HOME=/tmp`, at most 1 GB of memory, 2 CPUs and 512
processes, and the network of the package (the system at `BRX_URL`, and the internet). stderr
goes into stdout in order when the image has `/bin/sh`.

## image or build

- **`image`** when an existing image has everything: `python:3.12-slim` for Python with its
  standard library, `alpine` for a shell script with busybox (`sh`, `wget`, `sed`, `awk`; no
  `bash`, `curl` or `git`), `node:24-alpine`, etc. It's pulled the first time.
- **`build`** when the script needs more: dependencies, `curl`, `git`. The run can't install
  them itself (it isn't root, and nothing it installs outside `/shared` outlives the run). The
  Dockerfile is built with the folder as its context, and built again only when a file in the
  folder changes. Don't `COPY` the script's own files into the image: the folder is mounted as
  the working directory anyway, and the dependency layers then stay cached when only the code
  changes. Keep the folder small (no data files or virtualenvs in it; 256 MB at most).

### Python

```yaml
# /shared/scripts/hello/script.yml
description: Says hello
image: python:3.12-slim
command: ["python", "main.py"]
parameters:
  type: object
  properties: {who: {type: string}}
```

```python
# /shared/scripts/hello/main.py
import json, sys
params = json.load(sys.stdin)
print(f"Hello, {params.get('who', 'world')}!")
```

### Python with dependencies

```yaml
build: Dockerfile
command: ["python", "main.py"]
```

```dockerfile
FROM python:3.12-slim
RUN pip install --no-cache-dir requests==2.32.3
# or, faster for many: COPY requirements.txt /tmp/ and
# RUN pip install --no-cache-dir uv && uv pip install --system -r /tmp/requirements.txt
```

### A shell script with git

```yaml
build: Dockerfile
command: ["sh", "run.sh"]
```

```dockerfile
FROM alpine:3
RUN apk add --no-cache git curl jq
```

```sh
# run.sh: works in /tmp, keeps what it needs in /shared
set -eu
cd /tmp && git clone --depth 1 https://github.com/example/repo.git && git -C repo log -1 --oneline
```

## Params

A run's params are a JSON object (`{}` when none are given), at most 64 KB. When `script.yml`
has `parameters`, they're checked against it before the run starts, and a bad one is refused
with the reason. The script gets them as JSON twice: on **stdin**, and in **`SCRIPT_PARAMS`**.

## The environment

| Var | What |
|---|---|
| `BRX_URL` | The brxsys system's address: packages are at `$BRX_URL/pkg/<package>/...`. |
| `BRX_API_KEY` | The `{{package}}` package's token: `Authorization: Bearer $BRX_API_KEY`. Calls with it alone act as the package `{{package}}`. Never print it. |
| `BRX_USER_ID` | The user the run is for (empty when a package started it). |
| `BRX_USERNAME` | Their name, for messages. |
| `SCRIPT_NAME`, `SCRIPT_RUN_ID`, `SCRIPT_PARAMS` | The script, this run's id, the params. |

The script's own `env` can't override these.

**Acting as the user.** Add the header `brxsys-for-user: $BRX_USER_ID` to a call to make it the
user's in the target package, as if they had done it, e.g. so a task the script moves on the
kanban starts that column's automation (a move without a user starts none and flags the task).
Use it whenever the script does something on the user's behalf.

**What isn't reachable.** The vault's private entries and the pages that manage environments refuse
calls made for a user and calls of packages, so a script can't read the user's private secrets or
create, change or delete environments. Give it what it needs another way (e.g. a file in
`/shared` the user put there).

### Example: comment on the kanban's tasks

```sh
#!/bin/sh
# The kanban's API is in the kanban/boards skill. Its package is usually `kanban`.
set -eu
K="$BRX_URL/pkg/kanban/api"
auth="Authorization: Bearer $BRX_API_KEY"
me="brxsys-for-user: $BRX_USER_ID"
task=$(echo "$SCRIPT_PARAMS" | jq -r .task_id)
curl -sf -H "$auth" -H "$me" "$K/tasks?q=report&limit=20" | jq -r '.[] | "#\(.id) \(.title)"'
curl -sf -H "$auth" -H "$me" -H 'Content-Type: application/json' \
  -d '{"body": "Checked by a script."}' "$K/tasks/$task/comments" > /dev/null
```

With `build: Dockerfile` (`FROM alpine:3` + `RUN apk add --no-cache curl jq`), `command: ["sh",
"run.sh"]` and `parameters: {type: object, properties: {task_id: {type: integer}}, required:
[task_id]}`.

### Example: a reminder in an agent chat session

A script can start a chat session of the user's in the agent, or write to one of theirs (as a
message the agent answers, or as a note that costs no model call), and then send a push
notification whose link opens that chat. The agent's `notifications` skill (`<agent
package>/notifications`, usually `agent/notifications`) has the whole recipe, its API and a
ready-made script: read it before writing one. In short, with the user in the body (not the
`brxsys-for-user` header, which the agent refuses):

```sh
jq -n --argjson user "$BRX_USER_ID" '{user: $user, title: "Plants", text: "Water them.", reply: false}' |
  curl -sSf -H "Authorization: Bearer $BRX_API_KEY" -H 'Content-Type: application/json' \
    -d @- "$BRX_URL/pkg/agent/api/automations/sessions" | jq -r .url
```

answers the session's `url` (`/pages/agent/#<id>`), to send as the notification's `url`. The
notification also shows up in the shell's notification center, kept for 3 days.

## The shared folder

`/shared` is mounted in every run: the same folder you see with the shared-folder tools. A script
can read and write anything there, e.g. read a file the user uploaded or write a report for you
to read afterwards. Its files belong to uid 1000, like everyone else's there. Keep a script's
output files outside its own folder (e.g. `/shared/reports/`) when it uses `build`, or each run
changes the folder and the next one rebuilds the image.

## How a run ends

- **Exit code 0** is `succeeded`; any other is `failed` ("exited with code N").
- **`timed_out`**: it ran longer than `timeout_s` and was killed.
- **`stopped`**: someone stopped it.
- `failed` with no exit code: it never started, e.g. the image couldn't be pulled or built, or
  `script.yml` is broken; the error says why, and the output has the pull or build log.

At most 4 runs go on at once; the others wait as `queued`. A run's output is stdout and stderr
together, of which the last 1 MB is kept. Runs are kept for 30
days, and each script's last 50 longer. Print what you'd want to know when a run fails; don't
print secrets.

## Testing a script

1. Write the folder, then `GET /api/scripts`: the script must be there without an `error`.
2. `POST /api/scripts/<name>/runs` with `{"params": {...}, "wait_s": 60}`. The first run pulls or
   builds the image, which can take a minute or more: if the answer is still `queued` or
   `running`, `GET /api/runs/<id>` again a little later (or `POST /api/runs/<id>/stop`). Read the
   `status`, `exit_code`, `error` and `output`.
3. Fix, and run again until it does what it should, before scheduling it.

## Scheduling

`POST /api/schedules` with `{"script": "hello", "cron": "0 * * * *", "timezone":
"Europe/Budapest", "params": {...}, "note": "why"}` runs it on a cron expression of 5 fields
(minute, hour, day of month, month, day of week), read in the time zone (UTC by default):

| Cron | When |
|---|---|
| `0 * * * *` | every hour, on the hour |
| `*/15 * * * *` | every 15 minutes |
| `30 9 * * *` | every day at 9:30 |
| `0 9 * * 1-5` | weekdays at 9:00 |
| `0 0 1 * *` | the first of every month at midnight |

- The script and params are checked when the schedule is made; its runs run as whoever made it
  (the user, through `brx_request`).
- A time that comes while the schedule's last run is still going on is skipped, and times missed
  while the package was down aren't made up.
- `GET /api/schedules` shows each one's `next_run_at` and `last_run`: check that it's what you
  meant. `PATCH /api/schedules/<id>` with `{"enabled": false}` pauses one (or changes its cron,
  time zone, params, note or script); `DELETE /api/schedules/<id>` deletes it (its runs stay).
- If its script is deleted or changed so the params no longer fit, its runs fail with the reason
  and the schedule stays: fix the script or the schedule.

## As a step of a kanban automation

A script can be a `script` step of a kanban column's pipeline: the kanban's `pipelines` skill
says how. Such a run is the user's who moved the task, has the `source` `kanban`, gets
`KANBAN_TASK_ID`, `KANBAN_RUN_ID` and `KANBAN_STEP_ID` in its environment, and goes on along
success when it exits 0. It can call the kanban's API as above.
