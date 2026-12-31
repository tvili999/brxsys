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

**Something's wrong**, in the three-dot menu above each UI, has a UI written again that runs but isn't right. The model
gets its code, what the user says is wrong, if anything, and the errors it had while it was open. The agent isn't asked
and hears nothing of it.

- The UI stays as it is until the fix is there, and also when the fix fails or doesn't run.
- The fix is for every UI of the user that shows the same code, and so is **Go back to the one before**, which the menu
  has after a fix. Each fix knows which code it replaced, so going back works at any time, one step after the other.
- One that's answered stays as it is.
- Safari doesn't say what an error in the frame was, only that there was one. There it helps to describe the problem.

**A UI is used again** for the same description and level with data of the same shape: the same keys and kinds of values, whatever
the values are. The code is kept in the database, so UIs in old chats still show after a restart, or with another model.
Each user has their own, because the code may have something of the data it was written for in it.

**The model** depends on the `level` the agent asks for: `fast`, which is the default, or `capable` for a complex UI. The
agent doesn't name a model, so it doesn't have to know them.

- **The settings** (Settings → Packages → ui-maker → Models) give each level a model and an effort, for everyone. A
  change applies to the next UI. They also show how much each level's model wrote in the last 30 days.
- **By default** `fast` is Claude Sonnet 5.5 and `capable` Claude Opus 5.6, both at low effort. When several providers have
  it, the one that was installed first is used. Without it, `fast` uses a provider's small model and `capable` one that
  isn't small, or else the first one there is. The settings say so.
- **A chosen model that isn't there isn't replaced:** the UI says what's wrong, and so do the settings.
- What a model wrote before it failed isn't counted: providers don't say how much it was.

## Why the code can't do harm

The generated code isn't trusted: a model wrote it, from data that may come from strangers.

- It runs only in an iframe with `sandbox="allow-scripts"`. That has an origin of its own, so it can't reach the page
  around it, the user's session or any storage, and can't open windows, submit forms or navigate the page.
- The frame's Content-Security-Policy allows no network. The page's own policy (`frame-src 'none'` in
  `frontend/index.html`) keeps the frame from going to another address.
- The page takes only its height, that it started, and errors from it, and gives it only the data and the theme.

What stays possible:

- **WebRTC isn't covered by the policy.** `runtime.js` removes it from the frame, which code that wants to may get around.
- **Browsers may connect to an address before they block it**, for example for `<link rel="preconnect">` in WebKit. No
  request is sent, but whoever runs that address or its DNS can see the name that was looked up.

## Where things are

- `backend/src/uis.rs`: what the agent and the page call. `maker.rs`: making the UIs and keeping them. `models.rs`:
  choosing a model and asking it. `settings.rs`: which model each level uses, and how much it was used. `prompt.md`: what the model is told. `shape.rs`: the shape of data.
- `frontend/src/making.ts`: the state of a UI on the page. `UiMenu.tsx`: its menu, drawn by the page and not by the
  generated code, so it's there however broken that is. `frontend/src/settings/`: the settings page. `frontend/src/frame/`: the sandboxed frame.
