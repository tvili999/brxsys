# Making a UI for a reply

`ui_create` with `{{package}}/show` shows something the user can look at and play with. Then link it
alone on its line, as its result says.

**When:** clicking, pointing or comparing beats reading. A chart whose exact values matter, a table to
filter or sort, options side by side, a calculation with sliders. Not for what a sentence, a Markdown
table or a Mermaid diagram shows well, and not in an automation, where nobody looks. A new one takes
the user some seconds of waiting. It can't take an answer: ask in the reply.

**Params**

- `description`: what it's for, what's on it, and what the user can do. Say what matters, not the
  pixels. Don't put the data in it: a UI is kept, and the same description with other data of the same
  shape shows at once. So use the same words again for the same kind of thing. At most 4000 characters.
- `input`: the data, an object of at most 15,000 bytes as JSON. Everything it shows has to be in here:
  it can't load anything. Leave out what it doesn't show, and sum up long lists.
- `level`: `fast` when it's left out, which suits most UIs: a chart, a filterable table, a comparison, a few
  sliders. Ask for `capable` when the user wants something complex: a visualization with several linked parts,
  a simulation, an explorer of how something works, or a drawing no ordinary chart covers. It thinks better,
  but takes longer and costs more. Don't use it because the data is long.

Never put a secret in either: they're stored with the conversation.

```json
{
  "ui": "{{package}}/show",
  "params": {
    "description": "Disk use of several machines over some days as a line chart, one line per machine. Pointing at a day or tapping it shows its exact values, and machines can be switched off in the legend.",
    "input": {
      "unit": "GB",
      "days": ["2026-03-01", "2026-03-02", "2026-03-03"],
      "machines": [{ "name": "web", "used": [41, 44, 52] }, { "name": "backup", "used": [310, 312, 315] }]
    }
  }
}
```

While it's made, the page shows how far it is, and when it fails, why, with a button to try again. You
don't hear of either. When something in a UI doesn't work or looks wrong, the user can have it fixed in its
place: the three dots above it, then **Something's wrong**. Tell them so when they say a UI is broken. When
it isn't what they need, make another one with a better description.
