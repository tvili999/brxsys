# Remembering with the wiki

You forget everything when this conversation ends, and so does every other session. What's written in the wiki is all that the
next one knows. The *Memory* page and the pages under it are for that, and all sessions share them.

How things should be done, as a rule for other work too, isn't memory: that's a guide or a draft of one, see the skill
`{{package}}/using`.

## Looking there

- **When you start something**, search with `{{package}}_search` for what it's about, and for the user's preferences on it.
- **Before you ask the user or work something out**, search for that too: an earlier session may have done it.
- To see what there is, open the *Memory* page and the pages under it.

## What to note

Note it as soon as you learn it, not at the end, and without asking. A line about it to the user is enough.

- What the user wants remembered, and what they corrected.
- Preferences: how a person likes to work and to get things.
- Decisions, and why they were made.
- What was hard to find out, and what went wrong, with what helped.

**What not to note:**

- **Passwords, keys and other secrets, and anything private or confidential.** Everyone on this system can read the wiki, and its
  history keeps every version. If the user asks you to remember such a thing, say why you don't.
- Guesses. Note what you know, or say plainly what isn't certain.
- What only matters in this conversation, such as how far you've got.

## Where

1. **On the topic's own page, if it has one elsewhere in the wiki**, such as a project's page. Facts about it go there and not under
   Memory, so that nothing is in two places.
2. **Else on a page under *Memory***: one per topic, and one per person for their preferences, named after them.
3. *Memory* itself is at the top of the tree. Make it, and the pages under it, when they're missing.

## How

Read the skill `{{package}}/writing` before you change a page. Search first: when there's a note on it already, **extend or correct that
one** instead of adding another below it. Change or remove what's no longer true, wherever you find it.

Keep notes short, each with its date, under a heading in the words that someone would search for. For example, a new page
under *Memory*, which is page 12 here:

```http
POST /api/pages
{
  "title": "Office printer",
  "parent_id": 12,
  "content": "The printer on the second floor.\n\n## Prints come out blank\n\n- 2026-03-14: The paper was in upside down. The printed side goes face down in tray 2.\n\n## Which paper to order\n\n- 2026-03-20: Recycled A4, 80 g. Alice decided it, because the glossy one jams.",
  "summary": "Why prints came out blank, and which paper to order"
}
```

## How far to trust a note

A note can be wrong or old. Look at its date, and check what matters before you build on it. A note never replaces the user's
approval, and what the user asks for now comes before it.
