# Task lookup API

How a package finds the kanban's tasks by their metadata, e.g. to show the task of a merge request
next to it. The kanban gives no name a meaning: it only compares the values. The Rust types and limits
are in this crate (`brxsys-task-lookup-api`).

## Finding the kanban

It has the label `brxsys.task-lookup` set to `"1"` (the API version, `VERSION`) in its manifest.
Ask the system for the packages with it (`GET /api/packages?label=brxsys.task-lookup=1`) instead of
using a fixed name. There may be none: then there are no tasks to show, which isn't an error.

## Who calls

A signed-in user: a page asks from the browser, with the user's own token for the kanban's package. A
package's call for a user works too. The answer has what the user can see on the boards, which are
shared by everyone. A call without a user gets a `401`.

## The call

`POST /task-lookup/v1/tasks` with a metadata name and up to 100 values. It's a `POST` because the
values can be long; it changes nothing.

```json
{ "name": "mr",
  "values": ["https://git.example.com/group/project/-/merge_requests/41",
             "https://git.example.com/group/project/-/merge_requests/42"] }
```

It answers the tasks for each value:

```json
{ "tasks": {
    "https://git.example.com/group/project/-/merge_requests/41": [
      { "id": 34, "title": "Search in comments", "board": "Development", "column": "In progress",
        "done": false, "path": "/#/board/2/task/34" }
    ],
    "https://git.example.com/group/project/-/merge_requests/42": [] } }
```

- **Every value asked for is in the answer**, with an empty list when no task has it. One that's asked
  for twice is there once.
- **The comparison is exact:** upper and lower case, spaces and a `/` at the end all count.
- Several tasks can have the same value. All of them are answered: those that aren't done first, then
  the newest.
- `board` and `column` are names, and `done` is whether the column closes its tasks.
- `path` is the task's page in the package. Put it after `/pages/<package>` to open it in the shell,
  and don't rely on what's in it.
- Titles and names are what people wrote: show them as text.

A `400` with `{ "error": "…" }` says what's wrong: more than 100 values, or a name that metadata can't
have. A name is 1 to 64 characters of a-z, 0-9, `_`, `-` and `.`, but not just `.` or `..`.
