# Demo app

The smallest brxsys package, the example to start a new one from: a Rust backend (`backend/`) that
registers the app's pages with the system and serves the frontend, and a React frontend
(`frontend/`) built on `@brxsys/ui-kit`. It has a page (`/`, which can be pinned in the shell) and a
settings page (`/settings`, shown in the system's settings).

## UIs in the agent's chat

The app has two UIs the agent can show in its replies, one of each kind:

- `value`: a value of the app (its version, how long it's been up, who is signed in), in the middle
  of a sentence.
- `form`: a question with a field and a button, as a block. What the user sends is their answer,
  and the agent goes on from it.

To try them, ask the agent for them by name, e.g. "show me the uptime with the UI `demo_app/value`".
A package of your own would say in a skill which UIs it has and when to use them. The parts:

- `manifest.json` has the label `brxsys.ai-ui`, which is how the agent finds them.
- `backend/src/ui.rs` lists them (`/ai/v1/ui`), and checks the parameters of `value`.
- `frontend/src/ui/` has their pages, with `getUi()` of `@brxsys/client`: see
  [its README](../client/README.md#uis-in-the-agents-chat). The list is described in
  `agent/tool-api`.

## A tab in the kanban's tasks

A task with metadata named `demo` gets a tab of the app, which shows the task's title and that value
as they change. The parts:

- `manifest.json` has the label `brxsys.task-view`, which is how the kanban finds it.
- `backend/src/task_view.rs` lists the view (`/task-view/v1/views`), with the metadata it needs.
- `frontend/src/TaskViewPage.tsx` is its page, with `getTaskView()` of `@brxsys/client`.

The contract is in [`kanban/task-view-api`](../kanban/task-view-api/README.md).

## Running it

`docker-compose.yml` runs it in development, with hot reload, and tunnels it into a running system
as `dev_demo_app`; its header says how. Then open `http://localhost:8080/pkg/dev_demo_app/`.

## Phones

Package pages are used on phones too, inside the system's frame. The conventions are in the
ui-kit's README, under [Phones and touch screens](../ui-kit/README.md#phones-and-touch-screens).
This app shows them:

- `frontend/index.html` has the viewport meta every app uses (no page zoom, `viewport-fit=cover`,
  `interactive-widget=resizes-content`).
- `frontend/src/index.css` changes its layout at the kit's phone breakpoint, `@media (width <
  640px)`, written out since CSS variables can't be used in media queries. Use the kit's
  breakpoints rather than your own, so every package switches at the same widths.
- The kit's components already handle phones: `Container` pads 16px and around the notch,
  `Modal` opens as a bottom sheet, `Table` scrolls sideways inside its box, fields are 16px so iOS
  doesn't zoom in, and buttons get a 40×40px hit area on touch screens. Inputs or buttons you
  style yourself need the same.
- Nothing is shown only on hover: wrap hover-only reveals in `@media (hover: hover)` and show them
  by default otherwise.

Check pages at 375×667: nothing scrolls sideways, every action can be reached by touch, and forms
still work with the on-screen keyboard open.
