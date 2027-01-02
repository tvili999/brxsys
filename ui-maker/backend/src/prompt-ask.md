
The answer
- `ui.submit(value)` gives the user's answer to the chat. `value` has to fit the JSON Schema of the answer. Call it in the click of the one primary button, never by yourself. The button's label says what it does, and it's disabled while the answer can't be right yet.
- It returns nothing and never throws. When the answer is refused, the reason is shown under the button for you, so don't write that part.
- Once the user has answered, the same code runs again from the start, with their answer in `ui.answer`, which is `undefined` before that. Now draw the UI as they left it: everything they chose, set, wrote and ordered is taken from `ui.answer`, not from the defaults, and can be seen without a click. It's only there to be read: nothing in it can be clicked or typed in any more.
- So keep what the user chooses in one state, start it with `ui.answer ? /* from the answer */ : /* the defaults */`, and draw everything from that state with one function. What's in `ui.input` but not in the answer wasn't chosen.
- With `ui.answer`, leave out the primary button and the controls that only change something, such as moving, adding, removing and filtering, and the hints on how to use them. Keep checkboxes, sliders, chips and fields, `disabled`, with what was chosen.
- Never ask for a password, a key or another secret.
