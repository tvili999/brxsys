# UI maker

UIs made to order in the agent's chat. The agent describes a UI and gives its data, a model writes it, and it shows in
the reply.

## How a UI is made

1. The agent calls `ui_create` with `ui-maker/show`, a `description` and an `input`. The skill `making-uis` says when
   and how.
2. The agent tells the package (`prepare` in [`agent/tool-api`](../agent/tool-api/src/lib.rs)), which starts writing the
   UI and gives back a reference. The agent keeps that with the UI.
3. The page in the reply (`/show`) asks for the UI by its reference, says how far it is, and runs it when it's there.
4. When the UI fails while it starts, or shows nothing, the error goes back to the model, at most twice. After that,
   or when the model fails, the page says why, with **Try again**.

**A UI is used again** for the same description with data of the same shape: the same keys and kinds of values, whatever
the values are. The code is kept in the database, so UIs in old chats still show after a restart, or with another model.
Each user has their own, because the code may have something of the data it was written for in it.

**The model** is Claude Sonnet 5.5 at low effort. When several providers have it, the one that was installed first is
used. Without it, a provider's small model is used, or else the first one there is.

## Why the code can't do harm

The generated code isn't trusted: a model wrote it, from data that may come from strangers.

- It runs only in an iframe with `sandbox="allow-scripts"`. That has an origin of its own, so it can't reach the page
  around it, the user's session or any storage, and can't open windows, submit forms or navigate the page.
- The frame's Content-Security-Policy allows no network. The page's own policy (`frame-src 'none'` in
  `frontend/index.html`) keeps the frame from going to another address.
- The page takes only its height, that it started, and an error from it, and gives it only the data and the theme.

What stays possible:

- **WebRTC isn't covered by the policy.** `runtime.js` removes it from the frame, which code that wants to may get around.
- **Browsers may connect to an address before they block it**, for example for `<link rel="preconnect">` in WebKit. No
  request is sent, but whoever runs that address or its DNS can see the name that was looked up.

## Where things are

- `backend/src/uis.rs`: what the agent and the page call. `maker.rs`: making the UIs and keeping them. `models.rs`:
  choosing a model and asking it. `prompt.md`: what the model is told. `shape.rs`: the shape of data.
- `frontend/src/making.ts`: the state of a UI on the page. `frontend/src/frame/`: the sandboxed frame.
