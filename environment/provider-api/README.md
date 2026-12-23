# Environment provider API

How to write a package that provides environments (VMs, containers, remote machines…) to the
`environment` package, the core. The core runs nothing itself: it lists every provider's
environments on one page, gives the agent the `environment_*` tools (`environment_list`,
`environment_shell`, `environment_read_file`, …), and forwards each call to the provider that owns
the environment. The Rust types and constants are in this crate (`brxsys-environment-provider-api`);
the crate's docs say the same field by field.

A working example is the test provider, `environment/backend/examples/test-provider`
(`cargo run --example test-provider`); the core's tests run it in-process.

## Being found

Set the label `brxsys.environment-provider` to `"1"` (the API version, `VERSION`) in the package's
`manifest.json`:

```json
"labels": { "brxsys.environment-provider": "1" }
```

The core asks the system for the packages with that label every few seconds, so a provider shows
up (and goes) without restarting anything. It calls a provider through the system's proxy, at
`/pkg/<provider>/` followed by the paths below, with its package token: calls come with
`X-Brxsys-Source-Pkg` naming the core, and no user. A provider that doesn't answer, or answers
something else, is shown as *unavailable* with the reason, and its environments it last listed
stay, unavailable, until it's back.

## Endpoints (version 1)

All under `/env/v1/`, JSON in and out.

| Call | Path | Body | Answer |
| --- | --- | --- | --- |
| List | `GET /env/v1/environments` | | `EnvironmentList` |
| Run a command | `POST /env/v1/shell/run` | `ShellRun` | `ShellReport` |
| Wait for it | `POST /env/v1/shell/wait` | `ShellWait` | `ShellReport` |
| Send input / Ctrl-C | `POST /env/v1/shell/send` | `ShellSend` | `ShellReport` |
| Close a shell | `POST /env/v1/shell/close` | `ShellClose` | `ShellReport` |
| A session's shells | `POST /env/v1/shell/list` | `ShellList` | `[ShellInfo]` |
| Read a file or directory | `POST /env/v1/files/read` | `FileRead` | `Entry` |
| Write a file | `POST /env/v1/files/write` | `FileWrite` | `204` (any 2xx) |

### The list

```json
{
  "name": "Incus",
  "create_url": "/create",
  "environments": [{
    "name": "dev",
    "status": "running",
    "ready": true,
    "details": ["debian/13", "2 CPUs", "10.0.0.5"],
    "capabilities": { "terminal": true, "desktop": true, "create_delete": true, "start_stop": true },
    "detail_url": "/environments/dev",
    "screen_url": "/environments/dev/screen-only"
  }]
}
```

- Answer within 5 s (`LIST_TIMEOUT_SECS`) from what the provider knows; the core asks often.
- `status` is one of `creating`, `starting`, `running`, `stopping`, `stopped`, `error`,
  `unavailable`; `reason` says why when that needs saying. `ready` is whether shells and files
  work now: the core's tools refuse an environment that isn't ready, with its status and reason.
- `capabilities` says what the provider can do with it (`terminal`, `desktop`, `create_delete`,
  `start_stop`, `snapshots`, `resources`); missing ones are false.
- `create_url` and `detail_url` are paths in the provider's package (`/…`, not `//…`, no scheme):
  the iframes, below. Without `create_url` the provider can't make environments.
- `screen_url` (optional) is a path like those, to a page with only the environment's screen, for
  other packages to embed (below). Give it only with `capabilities.desktop`: the core drops it
  otherwise, and when it isn't a valid path (`valid_ui_path`), keeping the environment.

### Names

Environment names are unique across all providers, and valid: 1 to 63 lowercase letters, digits
and `-`, starting with a letter and not ending with `-` (`valid_name`). The core ignores an
environment with an invalid name. When two providers list the same name, the one that had it first
keeps it (or, new to both, the provider whose package name sorts first); the other's shows as an
error, with why, and can't be used until one of them is renamed or deleted.

So check a name before making anything: `GET /env/v1/names/<name>` on the core (the package with
the label `brxsys.environment-core`) answers a `NameCheck`:

```json
{ "name": "dev", "available": false, "owner": "environment-incus", "error": "dev is taken: Incus (environment-incus) has an environment with that name" }
```

`error` is a sentence for the create form. The core answers any package or user.

### Shells

The core keeps shells per *session* (the agent session calling the tool; opaque to the provider),
environment and shell name, and the provider keeps them: `ShellTarget` is
`{environment, session, shell}`.

- `run` opens the shell (persistent bash, as root) if it isn't open, runs the command, and waits
  up to `timeout_secs` (at most 600, `MAX_SHELL_TIMEOUT_SECS`). A command that doesn't finish
  keeps running; `wait` and `send` get its later output.
- Each report has the output since the last call (stdout and stderr together; keep the start and
  the end of long output, saying what was dropped) and `status`: `{"state": "exited", "code": 0}`,
  `running`, `idle`, or `{"state": "ended", "reason": "..."}`. `replaced` says why the last shell
  with that name ended, when a run had to open a new one.
- Commands get `BRX_URL` and `BRX_API_KEY`, no pager, and an apt that doesn't ask.
- Close a session's shells after 30 minutes without a call in it (`SHELL_IDLE_SECS`), and allow
  10 per session (`MAX_SHELLS_PER_SESSION`).

### Files

- `files/read` takes an absolute `path` and `max_bytes`, and answers what's there:
  `{"type": "file", "content": "<base64>"}`, `{"type": "too_big", "size": N}`,
  `{"type": "directory", "entries": [...]}`, `{"type": "symlink", "target": "..."}` (a link to
  nothing) or `{"type": "missing"}`.
- `files/write` replaces the file keeping its owner and mode, or makes it (root's, 0644) with its
  missing directories (root's, 0755). Content is base64, at most 10 MB (`MAX_FILE_BYTES`).
- Take request bodies up to 16 MB (`MAX_BODY_BYTES`): a 10 MB file is about 13.4 MB in base64.
  Web frameworks limit bodies by default (axum to 2 MB: add
  `.layer(DefaultBodyLimit::max(MAX_BODY_BYTES))`), and a provider that doesn't raise it fails
  every write over that with `413`.
- The core does the rest: line numbers, cutting, edits (read, replace, write) and the text the
  model sees, so every provider answers the same.

### Errors

A failed call answers an HTTP error with `{"error": "..."}`: one sentence the core shows as it is,
to the model as the tool's error and to the user on the page, e.g.
`dev is still booting: try again in a few seconds`. An environment the provider doesn't have is
`404`.

## Iframes

The core's pages show the provider's own pages in iframes, at `/pkg/<provider><path>`:

- **Create** (`create_url`): step 2 of the core's *New environment* modal, after the user picks the
  provider. The form checks the name (above), makes the environment and says so.
- **Detail** (`detail_url`): the whole content of the core's page for one environment (its status,
  actions, terminal, screen…), under the core's breadcrumbs.

Both are on the system's origin, like the core's page.

### The screen page

`screen_url`, for environments with a desktop, is a page with only the screen and its toolbar
(no tabs, status or actions), filling its frame, for other packages' pages (e.g. one that shows an
agent's desktop next to its chat) to show in an iframe. The core's environments API
(`GET /pkg/<core>/api/environments`) passes it on next to `detail_url`, with the provider, so they
needn't know the provider's paths: embed `/pkg/<provider><screen_url>`.

- It gets its token with the handshake below, from whichever page embeds it: that page's frame
  host must answer for the provider's package.
- An environment that's stopped, still being made, missing or without a screen says so in the
  page, and the screen connects by itself once it runs: the embedding page needn't watch.
- It posts no messages to the parent.

### Calling the provider's own API: the token handshake

An iframe gets the signed-in user's token for its own package from the core's page, as from any
brxsys page that embeds packages: `@brxsys/client` does it (its frame host answers only for the
package the iframe shows). By hand, post a `brxsys:token-request` with a `MessageChannel` port:

```js
const channel = new MessageChannel()
channel.port1.onmessage = ({ data }) => data.grant ? use(data.grant.token) : fail(data.error)
window.parent.postMessage({ type: 'brxsys:token-request', id: '1' }, location.origin, [channel.port2])
```

Then call the package with `Authorization: Bearer <token>`.

### Telling the core's page what happened

Post a message to the parent, on the page's own origin:

```js
window.parent.postMessage({ type: 'brxsys-environment:created', name: 'dev' }, location.origin)
```

The core only takes messages from the iframe it shows, on its own origin, with one of these types
(others are ignored). A `name` must be a valid environment name (above), or the message is ignored.

| `type` | Fields | From | What the core does |
| --- | --- | --- | --- |
| `brxsys-environment:created` | `name` | create | Closes the modal and opens the environment's page. |
| `brxsys-environment:cancel` | | create | Closes the modal. |
| `brxsys-environment:resize` | `height` (CSS px) | create | Sizes the modal's iframe to the content. |
| `brxsys-environment:changed` | `name` (optional) | either | Asks for the list again now (started, stopped, renamed…). |
| `brxsys-environment:deleted` | `name` | detail | Goes back to the list. |

List the new environment before posting `created`: the core asks for the list again and opens the
environment's page, which waits a few seconds for it to be listed before saying there's no such
environment.

Post `resize` whenever the form's height changes (an error message wrapping on a phone, a step
that adds fields), not only on load, or the modal's iframe scrolls. Measure the body, not the
document, which is never shorter than the iframe:

```js
new ResizeObserver(() =>
  window.parent.postMessage(
    { type: 'brxsys-environment:resize', height: document.body.scrollHeight },
    location.origin,
  ),
).observe(document.body)
```

The core's modal has its own Cancel (and Esc), so the form doesn't need one, though it may have
one. While the iframe loads the modal shows a spinner; when it answers an HTTP error, or something
that isn't a page, the modal shows the error instead, with a retry: the iframe's own error pages
aren't shown.

## Later versions

Computer use (screenshot, mouse, keyboard) for environments with `capabilities.desktop` comes in a
later version, at its own paths. The types are open where that matters: an unknown `status` or
shell `state` reads as `unknown`, and unknown fields are ignored.
