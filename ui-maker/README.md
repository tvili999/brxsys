# UI maker

UIs made to order in the agent's chat. The agent describes a UI and gives its data, a model writes it, and it shows in
the reply.

## How a UI is made

1. The agent calls `ui_create` with `ui-maker/show`, a `description` and an `input`, or with `ui-maker/ask`, which also
   takes the `output` that the user's answer has to fit. The skill `making-uis` says when and how.
2. The agent tells the package (`prepare` in [`agent/tool-api`](../agent/tool-api/src/lib.rs)), which starts writing the
   UI and gives back a reference. The agent keeps that with the UI.
3. The page in the reply (`/show` or `/ask`) asks for the UI by its reference, says how far it is, and runs it when it's there.
4. When the UI fails while it starts, or shows nothing, the error goes back to the model, at most twice. After that,
   or when the model fails, the page says why, with **Try again**.

**Something's wrong**, in the three-dot menu above each UI, has a UI written again that runs but isn't right. The model
gets its code, what the user says is wrong, if anything, and the errors it had while it was open. The agent isn't asked
and hears nothing of it.

- The UI stays as it is until the fix is there, and also when the fix fails or doesn't run.
- The fix is for every UI of the user that shows the same code, and so is **Go back to the one before**, which the menu
  has after a fix. Each fix knows which code it replaced, so going back works at any time, one step after the other.
- One that's answered stays as it is, with the code it had then.
- Safari doesn't say what an error in the frame was, only that there was one. There it helps to describe the problem.

**A UI is used again** for the same description, level and `output` with data of the same shape: the same keys and kinds of values, whatever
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

## When the agent uses one

The skill `making-uis` is pinned, so it's in every session's prompt, and the agent makes a UI when one fits, without
being asked for it.

**Nobody answers in an automation**, so `ask` is refused there, with an error that tells the model to go on without. The
agent says so in `unattended` ([`agent/tool-api`](../agent/tool-api/src/lib.rs)): a package wrote the message that it
replies to, not the user. Once the user writes in that session themselves, they can be asked. Subagents can't show
UIs at all.

## How a UI is answered

`output` is a JSON Schema. `output.rs` refuses the rules of JSON Schema that `misfit.js` doesn't check, so that none is
silently left out, and it refuses to ask for a secret: the vault's UI `request` is for that.

1. The generated code calls `ui.submit(value)` when the user clicks its button. The frame's runtime checks that the
   value fits `output`, and that the user really did something in the frame.
2. The page checks both again and gives the answer to the chat, where it becomes the user's next message. When it's
   refused, the reason shows under the button.
3. The page starts the same code again, now with the answer in `ui.answer`, and the code draws itself with the user's
   choices. The runtime locks it: controls are disabled, and the code hears of no more clicks and keys. The same
   happens after a reload, and in another tab that was open.
4. When the code fails with an answer, shows nothing or never looks at `ui.answer`, the page shows the answer as a plain
   list.

The answer itself is only kept in the chat. The package keeps that there is one, and for which code.

## Why the code can't do harm

The generated code isn't trusted: a model wrote it, from data that may come from strangers.

- It runs only in an iframe with `sandbox="allow-scripts"`. That has an origin of its own, so it can't reach the page
  around it, the user's session or any storage, and can't open windows, submit forms or navigate the page.
- The frame's Content-Security-Policy allows no network. The page's own policy (`frame-src 'none'` in
  `frontend/index.html`) keeps the frame from going to another address.
- The page takes only its height, that it started, errors and the user's answer from it, and gives it only the data, the
  theme, and what's asked and answered.
- **It can't answer for the user.** An answer counts only after a click or key press in the frame itself. The page alone
  can't tell: a click anywhere in the chat makes it active too, and code can take the focus. So `runtime.js` checks it
  in the frame, with what it took from the browser before the generated code ran, and sends the answer through a port
  that the code can't reach. It also has to see the user come into the frame, with the pointer or Tab, because code
  can take the focus while they type elsewhere.

What stays possible:

- **After any click in it, the code can answer what it likes**, as long as that fits `output`. The chat shows what was sent.
- **WebRTC isn't covered by the policy.** `runtime.js` removes it from the frame, which code that wants to may get around.
- **Browsers may connect to an address before they block it**, for example for `<link rel="preconnect">` in WebKit. No
  request is sent, but whoever runs that address or its DNS can see the name that was looked up.

## Where things are

- `backend/src/uis.rs`: what the agent and the page call. `maker.rs`: making the UIs and keeping them. `models.rs`:
  choosing a model and asking it. `settings.rs`: which model each level uses, and how much it was used. `prompt.md`,
  with `prompt-show.md` or `prompt-ask.md` in it: what the model is told. `shape.rs`: the shape of data. `output.rs`: which
  answers can be asked for.
- `frontend/src/making.ts`: the state of a UI on the page. `answering.ts`: the state of its answer. `UiMenu.tsx`: its menu, drawn by the page and not by the
  generated code, so it's there however broken that is. `frontend/src/settings/`: the settings page. `frontend/src/frame/`: the sandboxed frame.
