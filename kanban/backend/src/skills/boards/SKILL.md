# The kanban over HTTP

The kanban is a shared board of folders, boards, columns and tasks. Use its HTTP API with the
`brx_request` tool: `package` `{{package}}`, a `method`, a `path` under `/api` (e.g.
`/api/tree`), and a JSON `body` for `POST`, `PUT` and `PATCH`. The call is made for the user who
prompted you, and the board's history shows it as theirs, "via agent session <id>". Below, `$K`
stands for `/api`.

**Make every change (create, move, edit, comment) with `brx_request`.** A `curl` from a VM
(with its `BRX_URL` and `BRX_API_KEY`) acts as the package that provides the VM (e.g.
`environment-incus`), with no user: it can read, but a task it moves or creates into a
column with a pipeline starts no run and gets flagged ("Automation didn't start: the move had no
user"). Only an attachment's raw bytes need `curl` from a VM (never print the key):

```sh
K="$BRX_URL/pkg/{{package}}/api"; A="Authorization: Bearer $BRX_API_KEY"
```

Bodies are JSON. Errors come back as `{"error": "..."}`, with 400 for bad input, 404 for
something that's missing, and 409 when the state doesn't allow it (for example, deleting a column
that still has tasks). The error text says what to fix.

## Finding things

1. `GET $K/tree` lists the folders and boards, with their ids.
2. `GET $K/boards/<id>` returns a board with its `columns` (ids, names, `done`), `types`, and
   `tasks` (cards, by column and position).
3. `GET $K/tasks?q=<text or #id>&limit=20` searches titles across boards. Done tasks come last.
4. `GET $K/tasks/<id>` returns everything about a task: its description (Markdown), column and
   board, type, parent, `subtasks`, `depends_on` and `blocks`, `comments`, `attachments`,
   `metadata` (values by name, see below) and `flag` (why an automation flagged it, or null).
5. `POST /task-lookup/v1/tasks` (not under `/api`) finds tasks by a metadata value, e.g. the one of a
   merge request. See **Metadata** in `reference/api.md`.
6. `GET $K/events?task_id=<id>` (or `board_id=`, `limit=` up to 500) shows who did what, newest
   first. Page back through a long history with `before=<the last event's id>`.

## Changing things

- Create a task: `POST $K/tasks` with `{"board_id": 1, "title": "...", "description": "..."}`.
  Optional: `column_id` (default: the first column), `type_id`, `parent_id` for a subtask, and
  `metadata`, e.g. `{"branch": "12-search"}`.
- Edit a task: `PATCH $K/tasks/<id>` with any of `title`, `description`, `type_id` and
  `parent_id` (null makes it a task of its own again).
- Move a task: `POST $K/tasks/<id>/move` with `{"column_id": 3, "index": 0}`. Index 0 is the
  top, and an index past the end puts it at the bottom. A column on another board moves the task
  to that board.
- Comment: `POST $K/tasks/<id>/comments` with `{"body": "..."}`. The body is Markdown.
- Attach a value to a task under a name, e.g. the address of its merge request:
  `PUT $K/tasks/<id>/metadata/<name>` with `{"value": "..."}` adds or replaces it, and `DELETE`
  removes it. The task's page shows these, with `http(s)` addresses as links. The kanban gives no
  name a meaning; other packages may. Use it for what others look up by name, and comments for
  what people should read.

The full list (boards, columns, types, folders, dependencies, attachments and settings) is in
`reference/api.md`; read it before doing anything else.

## Watch out

- **Moving a task starts automations.** A task that enters a column with a pipeline starts a
  run of agent sessions, as the user the move was made for. A move or create without a user (a
  package's key, e.g. `curl` from a VM) starts no run and flags the task (the answer's `flag`
  says so); start it with `POST $K/tasks/<id>/runs`, made with `brx_request`. A move into a done
  column deletes the task's automation sessions. See the `{{package}}/pipelines` skill.
- **Deletes are final.** Deleting a board deletes its tasks, comments and files. Deleting a task
  deletes its comments, files and metadata. Ask the user before deleting anything you didn't create.
- **The boards are the team's.** To try something out, make a board of your own, e.g.
  `POST $K/boards` with `{"name": "test-<something>"}`, and delete it when you're done. Never test
  on boards people work on.
- You can only edit or delete your own comments: those made for your user.
