# Task view API

How a package shows a page of its own as a tab of the kanban's tasks. The kanban doesn't know what's
in it: it knows which tasks have the tab, tells the page which task it's in, and gives it the room.
The Rust types and limits are in this crate (`brxsys-task-view-api`); the page's side is
`getTaskView()` of [`@brxsys/client`](../../client/README.md#tabs-in-the-kanbans-tasks).

`demo-app` is a small example to copy: its tab is on tasks with `demo` metadata, and shows the
task's title and that value.

## Being found

Set the label `brxsys.task-view` to `"1"` (the API version, `VERSION`) in the package's
`manifest.json`:

```json
"labels": { "brxsys.task-view": "1" }
```

The kanban asks the system for the packages with that label every few seconds, and each of them for
its views, so a tab comes and goes on open pages without restarting anything.

## The list

`GET /task-view/v1/views` answers the package's views:

```json
[{ "name": "review", "title": "Changes", "icon": "git-pull-request",
   "path": "/task", "needs": ["mr"], "wide": true }]
```

| Field | |
| --- | --- |
| `name` | Names the view in addresses (`…/view/<package>/<name>`), so keep it: 1 to 64 characters of a-z, 0-9, `-` and `_`. |
| `title` | What the tab says, at most 40 characters. One word is best. |
| `icon` | One of those below. Without one, or with another, the tab has a default. |
| `path` | The page, a path in the package. It must start with `/` and stay in the package: no `//`, `\`, `.` or `..` segments (also not as `%2e`), spaces or characters outside ASCII. |
| `needs` | The metadata a task must have for the tab to be there, at most 10 names. Empty or left out: every task has the tab. |
| `wide` | `true`: while the tab is open, it has the whole page, and the task's description, subtasks and details are hidden. Otherwise the tab is as wide as Comments. |

Icons: `activity`, `book`, `bug`, `calendar`, `chart`, `check`, `clock`, `code`, `file`, `flag`,
`git-branch`, `git-commit`, `git-pull-request`, `globe`, `image`, `layers`, `link`, `list`,
`message`, `package`, `star`, `table`, `terminal`, `wrench`, `zap`.

- **The call comes from nobody:** without a user or a package. The list is the same for everyone,
  and not secret.
- Answer within 3 seconds, with status 200, at most 64 KB and 10 views. Redirects aren't followed.
- A view that's wrong is left out, and the others stay. The kanban's log says what's wrong.
- A package that stops answering keeps its tabs for 30 seconds, so that restarting it doesn't take
  away what someone is writing in one.

## The page

The kanban shows `/pkg/<package><path>` in an iframe named `brxsys-task-view-<n>`, on the system's
origin.

- It loads when the tab is first opened, and stays while the user looks at other tabs. It goes with
  the task's page, and when the task no longer has the metadata.
- It has the rest of the window's height, and scrolls inside. Under 640 px a wide one reaches the
  screen's edges, so it needs its own margins.
- Don't take the focus on load: the user may be going through the tabs with the arrow keys.
- Navigate in it with `location.replace` or `history.replaceState`. Back should leave the task, not
  go through the page's own addresses.
- When it answers an HTTP error, something that isn't a page, or a page outside the package, the
  kanban says so in its place and offers a retry.

**It acts as the signed-in user in its own package**, as any embedded page: it gets its token with
the handshake of `@brxsys/client` (`createSession`). It gets no token for the kanban, so the context
below is all it learns about the task. That comes from people, sessions and other packages: show it
as text, and check a value before using it, e.g. an address.

### Messages

On the system's origin, posted to `window.parent`. The kanban answers only the frames it shows, while
they show their package. `getTaskView()` and `openModal()` of `@brxsys/client` do this:

| Message | From → to | Answer |
| --- | --- | --- |
| `brxsys:task-view-context` `{ id }`, with a `MessagePort` | page → kanban | on the port: `brxsys:task-view-context` `{ id, context }`, and `brxsys:task-view-changed` `{ context }` at each change from then on |
| `brxsys:modal-open`, with a `MessagePort` | page → kanban → shell | as for any page (see [Modals](../../client/README.md#modals)) |

The context is the whole of it each time:

```json
{ "task": { "id": 34, "board_id": 2, "title": "Search in comments" },
  "metadata": { "mr": "https://git.example.com/group/project/-/merge_requests/41" } }
```

`metadata` has only the names in `needs`. An `id` is any text of the page's own, to tell the answer by.
