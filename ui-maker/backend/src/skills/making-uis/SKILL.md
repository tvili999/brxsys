# Making a UI for a reply

`ui_create` with one of these, then link it alone on its line, as its result says:

- `{{package}}/show` shows something the user can look at and play with.
- `{{package}}/ask` is answered by the user. What they send comes back as their next message.

**Use one by yourself when it fits.** The user doesn't have to ask for a UI, and you don't have to ask whether
they want one.

| It fits | Example | UI |
|---|---|---|
| You need several decisions or answers at once | the open questions of a plan or a new feature, each with your suggestion | `ask` |
| The user has to pick, rank, order or sort things, or wants help with it | which tasks go into a release, with your suggestion already picked | `ask` |
| There's data to explore | a chart whose exact values matter, a table to filter or sort, options side by side | `show` |
| Trying out values helps | what a loan costs, with sliders for its size and its years | `show` |

**It doesn't fit:**

- a yes/no question, a single question, or one whose answer is mostly text: ask it in the reply
- what a sentence, a Markdown table or a Mermaid diagram shows well
- when you could find out or decide the answers yourself: first look, then ask only what's left
- in an automation or a subagent, where nobody looks: there `ask` is refused, so go on without an answer

A new one takes the user some seconds of waiting.

**With `ask`**, find out first what there is to choose from, and give the choices in `input`, with the one you suggest and
why. Leave room for the user's own words where your choices may not be enough. Say in the reply only what
they need to know before they answer: don't repeat the questions there.

**Params**

- `description`: what it's for, what's on it, and what the user can do. Say what matters, not the
  pixels. Don't put the data in it: a UI is kept, and the same description with other data of the same
  shape shows at once. So use the same words again for the same kind of thing. At most 4000 characters.
- `input`: the data, an object of at most 15,000 bytes as JSON. Everything it shows has to be in here:
  it can't load anything. Leave out what it doesn't show, and sum up long lists.
- `output`, only for `ask`, where it's required: the JSON Schema of the answer, an object with `properties`, at most
  5000 bytes. See below.
- `level`: `fast` when it's left out, which suits most UIs: a chart, a filterable table, a comparison, a few
  sliders. Ask for `capable` when the user wants something complex: a visualization with several linked parts,
  a simulation, an explorer of how something works, or a drawing no ordinary chart covers. It thinks better,
  but takes longer and costs more. Don't use it because the data is long.

Never put a secret in any of them: they're stored with the conversation.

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

**An `ask`**

```json
{
  "ui": "{{package}}/ask",
  "params": {
    "description": "Pick which tasks go into the next release and put them in order. Shows each one's title and size in days, and the total size of those picked.",
    "input": { "tasks": [{ "id": 7, "title": "Dark mode", "days": 3 }, { "id": 9, "title": "Faster start", "days": 2 }] },
    "output": {
      "type": "object",
      "properties": {
        "task_ids": { "type": "array", "items": { "type": "integer" }, "minItems": 1, "uniqueItems": true, "title": "Tasks" }
      },
      "required": ["task_ids"],
      "additionalProperties": false
    }
  }
}
```

- The answer fits `output`, so say in it what you need: ids instead of titles, `enum` for choices, `minItems` when
  something has to be picked. Each value needs a `type`. These rules can be used: `enum`, `properties`, `required`,
  `additionalProperties`, `items`, `uniqueItems`, `minimum`, `maximum`, `minLength`, `maxLength`, `minItems` and
  `maxItems`. A `title` is what the user reads when that value is wrong.
- End your turn with the reply that shows it, and go on from the answer. The user may also write something else
  instead: then go on from that.
- It takes one answer. After that it stays in the chat with what they chose, and can't be changed. To ask again,
  make another one.
- **Never ask for a secret** (a password, a token, a key): that's refused, because you'd read the answer, and it's
  stored. Use the UI `request` of the package `vault` for it, as its skill `vault/secrets` says.

While it's made, the page shows how far it is, and when it fails, why, with a button to try again. You
don't hear of either. When something in a UI doesn't work or looks wrong, the user can have it fixed in its
place: the three dots above it, then **Something's wrong**. Tell them so when they say a UI is broken. When
it isn't what they need, make another one with a better description.
