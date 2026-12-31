# @brxsys/client

Browser helpers for package pages running inside the brxsys shell.

A package page loads anonymously. To act as the signed-in user, it asks the frame embedding it
for a token: a short-lived token for that user inside this package, refreshed before it expires.
The embedding frame (the shell, or a package page embedding other packages) decides which package
the page is; the page never says it.

```ts
import { createSession } from '@brxsys/client'

const session = createSession()
// Calls through the system's proxy carry the user: the package's backend gets
// X-Brxsys-User, X-Brxsys-Username and X-Brxsys-Source-Pkg.
const res = await session.fetch('api/me')
```

`session.getState()` / `session.subscribe()` work with React's `useSyncExternalStore`.

Background tabs throttle or freeze the refresh timer, so `session.fetch` waits for a fresh token
when the current one has run out (or is about to), asks again when the page comes back
(`visibilitychange`, `pageshow`, `online`), and retries a request refused with 401 once with a
fresh token. When the fresh token is refused too, refused requests aren't retried for a while
(10 s, doubling up to a minute), so a lost login doesn't ask for a token on every call. A token that
came meanwhile is still tried, and requests other than `GET` still ask for one.

Embedding other packages' pages (e.g. a dashboard):

```ts
import { packageUrl } from '@brxsys/client'

const host = session.frameHost()
iframe.src = packageUrl('weather', '/widget')
const unregister = host.register(iframe, 'weather')
```

The host answers only iframes registered with it, while they show a page of their package on the
system's origin.

## Modals

A page can ask the shell to open a page of any package on this system in a modal on top of
everything, e.g. the file viewer with a file. The shell owns the modal (backdrop, size, focus,
Escape, phones); the page in it is an ordinary package page with a token of its own package.

```ts
import { packageUrl } from '@brxsys/client'

try {
  const { result } = await session.openModal(packageUrl('file-viewer', '/view'), {
    size: 'full', // 'small' | 'medium' (the default) | 'large' | 'full'
    data: { files: [...] }, // any JSON, at most 1 MB serialized
  })
  // `result` is what the modal page closed with; undefined when the user dismissed it.
} catch {
  // The shell refused, or there's no shell (the page isn't embedded): open it in a new tab instead.
}
```

- The URL must be a page of an installed package on this origin, `/pkg/<package>/<path>`
  (relative URLs are resolved against the page's). Other origins, `/api/...`, `javascript:` and
  packages that aren't installed are refused.
- `full` is the whole viewport (a lightbox). Below 640 px wide every size is full-screen.
- Modals stack: a page in a modal can open another one on top. Escape closes the top one.
- The shell closes a modal on Escape in its own document, a click on the backdrop (not for
  `full`), and a × button it always draws in the top right corner, over the page. **A modal page
  leaves that corner free** (about 44 × 44 px), also for `full`, where the button sits over the
  page's own top bar. When the opener page goes (the user navigates the shell, or the opener
  navigates away), its modals close. On close, focus goes back to the element in the opener page
  that had it when the page asked.

In the page shown in the modal:

```ts
import { getModal } from '@brxsys/client'

const modal = getModal() // null when the page isn't shown in a modal
if (modal) {
  const { opener, data } = await modal.context() // opener: the opening page's package, per the shell
  // (the agent for a UI in its chat)
  modal.setTitle('Photo.jpg') // the dialog's accessible name
  modal.resize(content.offsetHeight) // small and medium modals grow to the content, up to the viewport
  modal.close({ chosen: 'a' }) // or close() without a result
}
```

`getModal()` also closes the modal on Escape in the page (a keydown in an iframe never reaches the
shell), unless a handler called `preventDefault()` on it, or a `<dialog>` or popover of the page's
own is open. In a modal page that doesn't call `getModal()`, the shell does the same itself; while
the page loads, focus stays on the × so Escape works then too. `close(result)` throws when `result`
isn't JSON or is over 1 MB as JSON, and the modal stays open. Small and medium modals are at least
120 px high, whatever `resize` says.

The protocol, in `src/protocol.ts`: messages on the system's origin, posted to `window.parent`.

| Message | From → to | Answer |
|---|---|---|
| `brxsys:modal-open` `{ id, url, size?, data? }`, with a `MessagePort` | opener → shell | on the port: `brxsys:modal-opened` `{ id }` or `brxsys:modal-error` `{ id, error }`, later `brxsys:modal-closed` `{ id, result? }` |
| `brxsys:modal-context` `{ id }`, with a `MessagePort` | modal page → shell | on the port: `brxsys:modal-context` `{ id, opener, data }` or `{ id, error }` |
| `brxsys:modal-close` `{ result? }` | modal page → shell | none |
| `brxsys:modal-resize` `{ height }` | modal page → shell | none |
| `brxsys:modal-title` `{ title }` | modal page → shell | none |

The shell answers only frames it shows itself (the package page, and modals), while they show
their package, and takes the opener's package from the frame, never from the message. For the UIs in
its chat, the agent's page passes `brxsys:modal-open` on, and only that. A modal's frame is named
`brxsys-modal-<n>`, which is how `getModal()` knows it's in one.

## UIs in the agent's chat

A package with the label `"brxsys.ai-ui": "1"` has UIs the agent can show in its replies: pages of
the package, in the middle of a sentence (`inline`) or on their own (`block`), which can take an
answer from the user. `agent/tool-api` describes the list the package's backend serves; this is the
page's side. `demo-app` has one of each kind, to start from.

```ts
import { getUi } from '@brxsys/client'

const ui = getUi() // null when the page isn't shown in the chat
if (ui) {
  const { params, reference, display, answered, answer } = await ui.context()
  // Draw it, then tell its size, and again when that changes (a ResizeObserver).
  const { width, height } = content.getBoundingClientRect()
  ui.resize({ width, height })
  // When the user is done: small JSON. It becomes their next message, which the agent reads.
  await ui.answer({ choice: 'a' })
}
```

- **Never put a secret in the parameters or the answer** (a password, a token, a key): both are
  stored with the conversation, and the model reads them. Keep the secret in your package, and
  answer with e.g. the name it's kept under.
- The page runs as the signed-in user, like any page of the package: `session.fetch` works as
  usual. The parameters come from a model, so treat them as a stranger's input: check them in the
  package, and don't do anything on load that the user should decide.
- `reference` is what the package's backend gave back when it was told of this UI, if it takes part
  in that (`prepare` in `agent/tool-api`), e.g. the id of what it started making for it. It's in the
  conversation, so check that the signed-in user may see what's behind it.
- The page has the chat's theme, as `data-theme` on `<html>`, which the chat also changes when its
  own changes.
- **It shows once it tells its size** with `resize`; until then the link's text stands in its place.
  A page that asks for its context but never tells a size shows after a moment at a default one, and
  one that doesn't ask within 20 seconds counts as broken, until it does. A block takes its height
  (at most 1200 px, then it scrolls) and is as wide as the reply, at most 560 px. An inline one
  takes its width too, and is at most 48 px high: about 22 px fits the line. Measure the content,
  not the page, which is as big as the chat made it.
- `answer(result)` rejects when `result` isn't JSON, is over 10 KB as JSON, or was refused: a UI
  takes **one answer**, and only when its listing has `answers`. The same page is shown again later
  (a reload, another tab), so draw it done when `answered` is true, with `answer`. `onAnswered` tells
  of an answer given while the page is open, its own too.
- Make the background of `html` and `body` transparent, so the reply shows through, and don't take
  the focus on load: the user may be writing. Leave a few px around fields for their focus ring,
  which the frame cuts off.
- Pages load when they come near the view, and may be loaded again, so keep nothing in them that
  the user would miss.
- `openModal` works in one, for what the frame is too small for, like a dialog: the agent's page
  passes the request on to the shell, and the answers come straight back. The modal's page gets the
  agent as its `opener`, not the UI's package, so **don't take the opener for who's asking**: any
  package can open the page with any data. The modal stays open when the UI's frame goes, so have its
  page do what mustn't get lost.

The protocol, in `src/protocol.ts`: messages on the system's origin, posted to `window.parent`,
which is the agent's page. It answers only the frames it shows, while they show their package. A
UI's frame is named `brxsys-ui-<n>`, which is how `getUi()` knows it's in one.

| Message | From → to | Answer |
|---|---|---|
| `brxsys:ui-context` `{ id }`, with a `MessagePort` | UI page → chat | on the port: `brxsys:ui-context` `{ id, context }`, later `brxsys:ui-answered` `{ answer }` |
| `brxsys:ui-resize` `{ width?, height }` | UI page → chat | none |
| `brxsys:ui-answer` `{ id, result }`, with a `MessagePort` | UI page → chat | on the port: `brxsys:ui-answer` `{ id, error? }` |
| `brxsys:modal-open`, with a `MessagePort` | UI page → chat → shell | as for any page (see Modals) |

## Tabs in the kanban's tasks

A package with the label `"brxsys.task-view": "1"` can show pages of its own as tabs of the kanban's
tasks. [`kanban/task-view-api`](../kanban/task-view-api/README.md) describes the list its backend
serves, what the kanban does with it, and the messages; this is the page's side:

```ts
import { getTaskView } from '@brxsys/client'

const view = getTaskView() // null when the page isn't shown in a task
if (view) {
  const { task, metadata } = await view.context() // the task as it is now
  const stop = view.onChange(({ task, metadata }) => {}) // whenever it changed
}
```

- `task` has `id`, `board_id` and `title`. `metadata` has only the names the view needs.
- The page runs as the signed-in user in its own package, as any page: `session.fetch` works as
  usual. It gets no token for the kanban.
- `openModal` works in it: the kanban passes the request on to the shell. The modal's page gets the
  kanban as its `opener`.

## Previewing files

`previewFiles` shows files in the file viewer package (any package whose manifest has the label
`"brxsys.file-viewer": "1"`; found through the system's package list, `GET
/api/packages?label=brxsys.file-viewer=1`, which a package page's token may read):

```ts
import { previewFiles } from '@brxsys/client'

button.onclick = () =>
  void previewFiles(session, [
    { src: '/api/files/3f2a…', name: 'photo.jpg', contentType: 'image/jpeg', size: 182_311 },
    { src: '/pkg/kanban/api/attachments/12', name: 'notes.pdf' },
  ], 0)
```

- A file's `src` is a path on the system's origin, and only `/api/files/<id>` (the system file
  store) and `/pkg/<package>/<path>` (a package's own file URL, fetched as the user) are shown;
  the viewer refuses anything else. `contentType` and `size` are optional.
- It opens `/pkg/<viewer>/view` in a `full` modal with `{ files, index }` as its data, and
  resolves when it closes. Without a shell (the page isn't embedded) it opens the viewer's full
  page for the file in a new tab (`/pages/<viewer>/view?src=…&name=…&type=…`, also
  `fileViewerPage`); without a viewer installed it downloads the file. Call it from a click, so
  the browser allows the new tab.

## Listening to the microphone

`listen` sends what the microphone hears to a speech-to-text provider (a package with the label
`"brxsys.stt-provider": "1"`, see `provider-stt/provider-api`) and tells what it understood:

```ts
import { listen } from '@brxsys/client'

const listening = listen({
  url: 'api/voice/listen', // your backend, which passes it on, or a provider's own `stt/v1/listen`
  token: session.token,
  start: { model: 'a-model' },
  onEvent: (event) => {
    if (event.type === 'phrase') console.log(event.text, event.start, event.end, event.took)
  },
  onSound: (samples) => {}, // optional: what the microphone heard, e.g. to tell how loud it is
  onEnd: (problem) => {}, // once; null when it was stopped, else why it ended
})
listening.mute(true) // it hears only silence, e.g. while the page itself speaks, until `mute(false)`
listening.stop() // the microphone is off at once, and the last phrases still come
```

The events are the provider API's, with their times by the page's clock. Browsers give the microphone
only to pages on HTTPS or localhost. Nothing is recorded: the sound goes out as it comes.

`openMicrophone(onSound, onLost)` gives the microphone alone, with the same echo cancellation: its sound
in pieces, and its `track`, e.g. for the browser's own `SpeechRecognition`.
