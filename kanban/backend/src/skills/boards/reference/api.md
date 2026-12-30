# Kanban API reference

Paths are under `/api` of the package `{{package}}` unless said otherwise, for the `brx_request`
tool (from a VM: `$BRX_URL/pkg/{{package}}/api`). In a `PATCH`, leave out a field to keep it as
it is. A field marked "nullable" takes `null` to clear it.

## Folders and boards

| Call | Body / query | Notes |
|---|---|---|
| `GET /tree` | | Folders (`parent_id`) and boards (`folder_id`). |
| `POST /folders` | `name`, `parent_id`? | |
| `PATCH /folders/<id>` | `name`?, `parent_id`? (nullable) | |
| `DELETE /folders/<id>` | | Its folders and boards move up a level. |
| `POST /boards` | `name`, `folder_id`?, `description`?, `color`?, `columns`? | `columns` is `[{"name", "done"?}]`. The default is To do, In progress and Done. |
| `GET /boards/<id>` | | The board, `columns`, `types` and `tasks`. |
| `PATCH /boards/<id>` | `name`?, `description`?, `color`?, `folder_id`? (nullable) | |
| `DELETE /boards/<id>` | | Deletes everything on it. |

The colours (of boards, task types and agent steps) are `accent`, `blue`, `peach`, `green`,
`rose` and `neutral`.

## Columns

| Call | Body | Notes |
|---|---|---|
| `POST /boards/<id>/columns` | `name`, `done`? | Added at the end. A `done` column closes the tasks in it. |
| `PATCH /columns/<id>` | `name`?, `done`? | |
| `POST /columns/<id>/move` | `index` | Position among the board's columns, 0 for the first. |
| `DELETE /columns/<id>` | | Only an empty column, and a board keeps at least one. |

## Task types (per board)

| Call | Body | Notes |
|---|---|---|
| `GET /boards/<id>/task-types` | | |
| `POST /boards/<id>/task-types` | `name`, `color`, `icon` | The icons are `diamond`, `book`, `check`, `bug`, `wrench`, `flag`, `star`, `zap`, `layers` and `file`. |
| `PATCH /task-types/<id>` | `name`?, `color`?, `icon`? | |
| `DELETE /task-types/<id>` | | Only when no task has the type, and a board keeps at least one. |

## Tasks

| Call | Body / query | Notes |
|---|---|---|
| `GET /tasks` | `q` (text or `#12`), `limit` (1–100, default 20) | Short references: id, title, type, board, column, `done`, `waiting_on`. |
| `POST /tasks` | `board_id`, `title`, `description`?, `column_id`?, `type_id`?, `parent_id`?, `metadata`? | `metadata` is an object of names and values. |
| `GET /tasks/<id>` | | Full detail. See the `boards` skill. |
| `PATCH /tasks/<id>` | `title`?, `description`?, `type_id`?, `parent_id`? (nullable) | |
| `POST /tasks/<id>/move` | `column_id`, `index` | Can start an automation (see the `pipelines` skill). |
| `DELETE /tasks/<id>` | | With its comments, files and metadata. Its subtasks stay, as tasks of their own. |
| `POST /tasks/<id>/dependencies` | `depends_on` | The task waits on that one. |
| `DELETE /tasks/<id>/dependencies/<other>` | | |
| `PUT /tasks/<id>/metadata/<name>` | `value` | Adds the value or replaces the one of that name. The value it has already changes nothing. |
| `DELETE /tasks/<id>/metadata/<name>` | | `404` when there is none. |
| `DELETE /tasks/<id>/flag` | | Clears an automation's flag. |
| `POST /tasks/<id>/runs` | | Runs the pipeline of the task's column again (see the `pipelines` skill). |

**Metadata** is text values under names, which the kanban gives no meaning. A name is 1 to 64
characters of `a-z`, `0-9`, `_`, `-` and `.` (but not just `.` or `..`). A value is up to 2,000
characters and not empty. A task has at most 50. It stays when the task moves, also to another
board. `GET /tasks/<id>` has it as `metadata`; the tasks of `GET /boards/<id>` don't. Changing it
never starts an automation.

**To find tasks by a value**, `POST /task-lookup/v1/tasks` (at the package's root, not under `/api`)
with `{"name": "mr", "values": ["https://example.com/41"]}`, up to 100 values. It changes nothing, and
answers `{"tasks": {"<value>": [...]}}` with every value asked for: its tasks' `id`, `title`, `board`
and `column` (names), `done` and `path` (the task's page, after `/pages/{{package}}`), those that
aren't done first, then the newest. The comparison is exact. It needs a user, so use `brx_request`: a
`curl` from a VM gets a `401`.

## Comments and files

| Call | Body | Notes |
|---|---|---|
| `POST /tasks/<id>/comments` | `body` (Markdown) | |
| `PATCH /comments/<id>` | `body` | Only your own. |
| `DELETE /comments/<id>` | | Only your own. |
| `POST /tasks/<id>/attachments?filename=<name>` | The file's raw bytes, with its `Content-Type` | E.g. `curl --data-binary @shot.png -H 'Content-Type: image/png'`. At most 200 MB (`413` over it). Link it in Markdown as `api/attachments/<id>`. |
| `GET /attachments/<id>` | | Downloads the file, or one byte range of it with `Range` (`206`). |
| `DELETE /attachments/<id>` | | |

## History

`GET /events?board_id=&task_id=&before=&limit=` (limit 1–500, default 50) returns events, newest
first: `id`, `kind` (e.g. `task.moved`, `run.started`), `summary`, `data`, `actor` and `at`. With
`before=<event id>` only those older than that event: pass the last one's id to page back, until
the answer is empty.

Metadata set on a task is a `task.metadata_set`, and removed a `task.metadata_removed`: their `data`
has the `name` and the values `before` and `after` (null when there was or is none). What a task was
made with is in the `metadata` of its `task.created`.

## Settings: the agent limits

`GET /settings` and `PATCH /settings` with any of `max_agents`, `max_agents_per_board` and
`max_agents_per_task`; `null` means no limit. `max_agents` and `max_agents_per_task` cap how many
automation steps (agent sessions) run at once, in total and for one task. `max_agents_per_board`
caps how many **tasks** of one board are in flight at once: automations finish a task (its runs
go on from column to column) before taking up the next. Steps over a limit wait in a queue.

Who's next: steps of tasks in flight first; then, when a board has room, the next waiting task in
its line: columns from right to left, cards from top to bottom (dragging a card changes its
place). A task leaves flight when its run is flagged, moves it to a column without automation or
ends without moving it, or when a person moves or deletes it. The boards take turns, by id.

## Automations

Pipelines and runs (`/boards/<id>/pipelines`, `/columns/<id>/pipeline`, `/tasks/<id>/runs`,
`/runs/<id>` and `/runs/<id>/stop`) are covered in the `{{package}}/pipelines` skill.
