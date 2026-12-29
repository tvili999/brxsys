# wiki

One shared tree of Markdown pages. Everyone who can sign in sees and edits all of them, and so do
their agent sessions, through the HTTP API below. Every change is kept as a version.

## Pages

- A page has a title, Markdown content, a parent (or none) and a place among its siblings. They nest
  without a depth limit.
- Its link goes by its id, so it survives renames and moves: `#/page/<id>` in the pages' Markdown,
  `/pages/wiki/#/page/<id>` anywhere else. With `?at=<heading>` after it, it goes to a heading, named in
  lowercase with `-` for spaces and without punctuation (`-2`, `-3`, … for others alike).
- Images and files are stored by the wiki and linked as `api/files/<id>`. They're never deleted, as
  older versions may show them.
- Deleting a page hides it with its subpages. Restoring it, from "Deleted pages" below the tree, brings
  back exactly those.

## The editor

The page is edited as it looks, with no separate mode. It's built on ProseMirror, and its document is
read from Markdown and written back with every change (`frontend/src/editor/`).

- **What isn't edited keeps its source**, character by character: every block, and within lists and
  tables every top-level item and row. Opening a page never changes it. An edited block is written
  anew, with the page's own markers (`*` or `_`, `-` or `*`, …).
- Markdown works while typing: `## `, `- `, `1. `, `[ ] `, `> `, ```` ``` ````, `---`, `**bold**`,
  `| a | b |` and Enter. `[[` finds a page to link to. The "+" in the header inserts everything else.
- Selected text gets a toolbar, also reached with Alt+F10. Ctrl/Cmd+K is for links while text
  is selected or the cursor is in a link, and opens the search otherwise. Ctrl/Cmd+Alt+0 to 6 are for text
  and headings. Tab indents and goes through a table's cells; after Escape it leaves the text.
- Raw HTML and link definitions are shown and edited as their source, and never run. Images from
  elsewhere aren't loaded.
- Empty lines, and spaces at the end of one, aren't kept: Markdown has no place for them.

## Versions

- Creating, editing, renaming, moving, deleting, restoring and going back each leave a version: who, when, a
  short summary, and the title, content and place after it. A change by an agent session also names
  the package and the session (`X-Brxsys-Session`).
- One person's saves less than 10 minutes apart, with no other change between, are one version. What
  a session or another package does is never merged.
- **A save names the version it's based on.** If the page changed since, it's refused. A page's
  version number goes up with every save, also with one that's merged into the version before, so
  numbers can be missing in the list.
- The page saves while you type. When a save is refused, your text stays, and you choose between
  loading the other version and saving yours over it. Unsaved text survives going to another page and
  a reload (in the tab's session storage).

## History

The clock in a page's header opens its history (`frontend/src/history/`): its versions, and the page as
the picked one left it, with what it added and removed marked on the formatted page.

- The two versions are compared as the editor's documents, by block, list item, table row and column,
  and within an edited paragraph by word. What only changed how the Markdown is written isn't marked.
- A session's change links to the session, in the package that made it (`/pages/<package>/#<session>`).
  Its title comes from that package's `GET api/sessions`, as the viewer: sessions they can't see and
  deleted ones are shown without a link.
- **Going back to before a change** returns the page's title, content and place to what they were, as a
  new version, so it can be undone the same way. The changes after it are undone too. When the page it
  was under is deleted, or is one of its own subpages now, the page stays where it is.

## Comments

Selected text gets **Comment** in its toolbar (Ctrl/Cmd+Alt+M), which starts a thread on it. The text is marked, and
its thread is beside it on the right, or over the page on narrow screens when the text is tapped.

- **They're not in the page.** They're kept beside it: never in its Markdown or its versions, nor searched.
- **A thread stays on its text** (`frontend/src/comments/anchor.ts`). It remembers the text as it reads, with 64
  characters from each side, as it was last seen and as it was at first. While the page is open the editor carries it
  through the changes. After others' changes, a reload or going back in the history, it's looked for: exactly as it was,
  then edited, by the fewest words added, removed or replaced, then moved elsewhere. The same words in a line that was
  beside it all along aren't it.
- **When the text is gone**, the thread is listed below the page with the text it was about. It goes back to the text
  when that comes back.
- The page that shows a change saved tells the backend where the texts are now (`PUT /pages/<id>/anchors`), so many
  small changes don't lose them.
- One's own comments can be edited and deleted, also those a session wrote for one deleted. Everyone can reply to a
  thread, resolve it and reopen it. Resolved ones are in the page's menu.

## Search

Ctrl/Cmd+K, or the box over the tree, searches all pages by words and by meaning (`backend/src/search/`).

- **Passages** are what's searched: a page is split at its headings, and long sections further, at
  paragraphs, to fit the model. The page's title and the pages it's under count too.
- **By words** it's SQLite's FTS5, ignoring case and accents. A name or command with punctuation in it is
  found as a whole. It always works.
- **By meaning** needs a package with the label `brxsys.embedding-provider`, such as `provider-embeddings`,
  and one of its models chosen in the wiki's settings, under "Search". Vectors are kept in the wiki's own
  database and compared one by one. Pages and headings without a text of their own are only found by words.
- The two lists are put together by reciprocal rank fusion. A passage found by words counts by how much of
  the query it has. Search by meaning always has a closest passage, so with it there are nearly always
  results.
- **Indexing** goes on in the background, also after a restart: only passages that changed are embedded
  again. Another model gets an index of its own, and search uses the old one until that's complete.
- While the provider is down, search is by words, and the settings page says what's wrong. What's
  missing is embedded once it's back.

## For agent sessions

- **The tool** `search` (`wiki_search` in a session, `backend/src/tools.rs`) gives the search's best passages
  as text: each with its page, heading, place in the tree and link, and in full. It gives 5 by default and at
  most 20, and needs no approval.
- **Three skills** (`backend/src/skills/`). The first two are pinned: every session sees their descriptions, so those
  carry the message. A test runs the skills' examples, the `http` blocks.
  - `using`: how things should be done. Sessions look for the rules before a choice and check their result against
    them. It also tells how to search, open and link pages, and about comments. The guides are listed on a top-level page
    called *Guides*. Sessions write new rules as pages titled `[Draft] …`, which the user accepts or rejects.
  - `memory`: what sessions need to remember. They note it by themselves under a top-level page called *Memory*,
    or on the topic's own page if it has one.
  - `writing`: where things go and how to change pages safely.
- Sessions change pages through the HTTP API with the agent's `brx_request`, as their user. Each change is
  in the page's history with its session.

## HTTP API

Under `/pkg/wiki/api`, e.g. with the agent's `brx_request`. Bodies and answers are JSON; errors are
`{ "error": "…" }`. Reading needs a user or a package, changing something a user (`403` without).

| Call | |
|---|---|
| `GET /tree` | `{ pages: [{ id, parent_id, position, title, version, updated_at, depth }] }`, each page followed by its subpages. |
| `GET /pages/<id>` | The page: `title`, `content`, `version`, `parent_id`, `position`, `path` (the pages it's under, from the top), `subpages`, and who created and changed it when. |
| `POST /pages` | `{ title, content?, parent_id?, index?, summary? }`. `index` is the place among its siblings, from 0; the end without it. |
| `PATCH /pages/<id>` | `{ version, title?, content? }`, or `{ version, title?, replacements: [{ old_text, new_text }] }`, each with a `summary?`. |
| `POST /pages/<id>/move` | `{ parent_id?, index? }`. `parent_id: null` is the top; without it, the parent stays. `index` doesn't count the page itself; without it, the page goes to the end of a new parent, and stays where it is under the same one. |
| `DELETE /pages/<id>` | |
| `POST /pages/<id>/revert` | `{ before, version }`: goes back to before the version `before`. `version` is the page's latest; `409` as with `PATCH` when it isn't. Answers with the page, and in `stays` why it couldn't go back to its old place, else `null`. |
| `POST /pages/<id>/restore` | To its old place, or the top if the page it was under is deleted. |
| `GET /deleted` | The deleted pages, who deleted them (`deleted_by`, `package`, `session_id`) and when, and how many subpages would come back with each. |
| `GET /pages/<id>/versions` | Newest first, without the contents. `?limit=` (50 by default), and `?before=<version>` for the next part. Also of a deleted page. |
| `GET /pages/<id>/versions/<version>` | The page as it was after that change, the version before it (`previous`, `null` for the first), how many came `later`, and the page's `latest`. |
| `GET /pages/<id>/threads` | The page's threads, the oldest first: `[{ id, quote, prefix, suffix, position, original_quote, …, resolved_at, resolved_by, comments: [{ id, body, username, package, session_id, created_at, edited_at }] }]`. `quote` is the text it's about as last seen, `original_quote` as it was at first. `?resolved=false` gives only the open ones, `true` the resolved. |
| `POST /pages/<id>/threads` | `{ quote, prefix?, suffix?, position?, body }`. `quote` is a piece of the page's text as it reads, without the Markdown. |
| `PUT /pages/<id>/anchors` | `{ version, anchors: [{ thread_id, quote, prefix, suffix, position }] }`: where the texts are in that version. `409` when it isn't the latest. |
| `POST /threads/<id>/comments` | `{ body }`: a reply, in plain text. `409` when the thread is resolved. |
| `POST /threads/<id>/resolve`, `…/reopen` | |
| `PATCH /comments/<id>`, `DELETE /comments/<id>` | `{ body }`. Only one's own (`403`). A thread goes with its last comment. |
| `GET /search?q=<query>&limit=<n>` | The best passages, 10 by default and at most 50, up to 3 of a page: `{ results: [{ page_id, title, heading, path, snippet, link }], by_meaning, problem }`. `heading` is `null` for a page's start, `link` is `#/page/<id>?at=<heading>`, and `problem` says why it wasn't searched by meaning though a model is chosen. |
| `GET /search/settings` | The models on offer (`providers`), the one chosen (`model`), and how far its indexing is (`done` of `total` passages). While `replacing`, search still uses the index from before, with the model `until_then`. |
| `PUT /search/settings` | `{ model: { provider, id } }`, or `{ model: null }` to search only by words. |
| `POST /files?filename=<name>` | The file as the raw body, with its `Content-Type`. At most 200 MB. |
| `GET /files/<id>` | |
| `GET /events/stream` | Server-sent events: `event` with `{ page_id, kind, version, by }` for each change. The kind is a version's, or `comment` for the page's comments. |

- `PATCH` answers `409` with the page as it is now in `current` when `version` isn't the latest.
- Each `old_text` must be in the page exactly once. Replacements are made one after the other, all of
  them or none.
- A `summary` is what the page's history says about the change, in at most 300 characters on one line.
  Without one it only says that the text was edited. Such a change is a version of its own, but the same
  person's own edits in the 10 minutes after it are still merged into it, and describe it anew.

## Development

`docker compose up -d --build` with `BRXSYS_API_TOKEN` in `.env`, like the other packages; it's
tunnelled in as `dev_wiki`. Checks: `cargo test` and `cargo clippy --all-targets` in `backend/`,
`npx tsc -b`, `pnpm -s lint` and `pnpm -s test` in `frontend/`.
