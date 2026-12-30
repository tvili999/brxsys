# Repos

Shows a merge request's changed files in a tree, their changes, and what's said about them, all together
or commit by commit. Users
comment on lines or on the whole merge request, answer, resolve, and merge, under their own name. It knows no GitLab and no GitHub: a merge request comes from a provider package, found by
its label, and the contract of those is in [`provider-api`](provider-api/README.md).

- **In a task of the kanban**, as the tab "Changes" of tasks that have `mr` metadata: the merge request's
  whole address, e.g. `https://gitlab.example.com/group/project/-/merge_requests/41`.
- **On its own page**, from its project's list or by typing the address. The page's address has it after
  the `#`, with the picked commit, so both can be linked.

The page itself opens with the user's favorite projects from all their git hosts: how many merge
requests are open in each, and when something last happened there.

The page asks the providers from the browser, as the signed-in user. The backend serves the
page, lists the tab, and keeps each user's favorite projects.

## Favorite projects

They're in `repos.db` in the package's data, so a user has the same ones on every device. A favorite is the
project's address, with the name it had last. The backend never sees a token and asks no host: when the
page finds a project under another address, it tells the backend (`/api/favorites/known`). Only the one
project that changes is sent, never the whole list, so two open tabs don't undo each other's changes.

The numbers are from the providers, two projects at once for each host. The browser keeps the last ones
and shows them until the new ones arrive. While a host can't be reached, its projects stay, and it's
asked again every 30 seconds. Projects are found in the providers whose `projects` is true.

## A project's merge requests

A project has a page of its own, also when it's no favorite: `#project=<its whole address>`, with `state`
and `search` when they aren't the first ones. A merge request opened there has the project in its address
too (`#project=…&review=…`), so the way back is known after a reload.

- The host filters, searches and sorts. The next ones are asked for when the end of the list comes near.
- The list is asked for again every 30 seconds while it's visible. What's being read stays where it is.
- Going back from a merge request finds the list as it was, at the same place. The page keeps it as
  long as it stays with that project.
- The tasks of the merge requests come from the packages with the label `brxsys.task-lookup`
  ([`kanban/task-lookup-api`](../kanban/task-lookup-api/README.md)), in one call for all that are new.
  The list never waits for them: without an answer, the rows have no task.
- It's there for providers whose `reviews` is true.

## A project's graph

The second view of a project, `#project=…&view=graph`, with `branch` when it's of one branch: its branches and
commits with their lines, as in the Git Graph of VS Code. It's there for providers whose `graph` is true.

- **The provider gives pages of commits, the viewer draws them.** Each row is laid out from the ones above it
  only, so what's drawn doesn't change when more are loaded. Commits that no branch or tag leads to are left out,
  such as the trial merges of a git host.
- The default branch has the left lane to itself. A lane is used again once its line has ended.
- Every 30 seconds it asks where the branches are, and for the commits only when one of them moved. What's being
  read stays where it is: the opened commit, or else the first row in sight.
- When the commits changed under a page, all of them are read again from the start, so none is there twice or left out.
- The search looks through the loaded commits, by title, author and the start of a hash.
- A branch's merge request is found by the branch's name among the open ones. Those from forks don't count.
- A commit's changes have an address of their own, `#project=…&commit=<its whole hash>`, with `file` for one of its
  files. A merge commit is compared with its first parent.

## Where things are in `frontend/src`

| | |
|---|---|
| `open.ts`, `contract.ts` | Choosing the provider of an address, asking it, and checking what it answers |
| `home.ts`, `favorites.ts`, `hosts.ts`, `numbers.ts` | The favorite projects: the list and its changes, whose host each is at, and their numbers |
| `picker.ts`, `projects.ts` | The projects to choose from, host by host, and reading what a provider says of them |
| `diff.ts`, `tree.ts`, `files.ts` | Reading diffs, building the tree, and what's shown of each file |
| `commits.ts`, `message.ts`, `commitLog.ts` | Reading the commits, their messages as Markdown, and asking for their files and line counts |
| `pageHash.ts` | What the page's address says after the `#` |
| `openProject.ts`, `reviewList.ts`, `reviews.ts` | The project that's open, with its merge requests: the pages of the list, asking again, and reading them |
| `graph.ts`, `history.ts`, `projectCommits.ts` | The graph that's open: its pages, asking again, reading them, and its opened commits |
| `lanes.ts` | Which lane and colour each commit's line has |
| `graphPlaces.ts`, `graphDrawing.ts`, `graphSearch.ts` | Where each row is, the lines as SVG, and what the search finds |
| `useGraphRows.ts` | Which rows are drawn, going through them with the keyboard, and keeping what's being read in place |
| `tasks.ts` | The tasks of merge requests |
| `keptRows.ts` | The rows in sight stay where they are when the list changes |
| `discussions.ts`, `places.ts`, `grouped.ts` | Reading the discussions, and finding where each is: at its lines, or listed as outdated |
| `kept.ts`, `drafts.ts`, `arrived.ts`, `talk.ts` | Writing: what's kept in the browser, whether a comment arrived, and sending it once |
| `merging.ts`, `merger.ts` | Reading whether it can be merged, with the words for why not, and merging and rebasing it once |
| `use*.ts` | What the views show and do: the merge request, its files, its discussions, the tree and the layout |
| `Lines.tsx` | The lines. All have the same height, so only those near the window are drawn. The browser's own search finds only those. |
| `keepPlace.ts` | What's being read stays where it is when something comes in above it |

## One commit

- The bar above the files is there when the provider has the commits. A commit's changes are shown like all
  the changes, but without comments. Drafts stay, and are back with all the changes.
- What's picked is found in the commits of the version that's shown. When it isn't there, as after a
  rebase, all the changes are shown, with a note.
- Line counts that the list of commits lacks are asked for while the list is open, four at a time from the
  newest.
- A message is Markdown like a comment. Trailers such as `Co-authored-by` keep their own lines.

## Comments

- **Nothing written is lost.** A draft is in the browser's storage from its first letter until its
  comment is surely there, so also after a reload or in another tab. The field says so when the browser
  doesn't keep it. Drafts from when the package had another name are taken over when their merge request
  is opened.
- **Nothing is sent twice.** Without a clear answer, the viewer looks among the discussions whether the
  comment arrived, and only then offers to send it again.
- A comment goes to the version it was written on. Discussions and the version are asked for every 30
  seconds while the page is visible. New comments come in by themselves, new changes when the user says so.
- Comments are Markdown by others: HTML in them is shown as text, and images are only links.

## Merging

- The button is there when the provider can merge and the user may. When it's off, the reason is beside or
  under it, and the page asks more often while that can pass by itself.
- **Only the version on the screen is merged.** It goes along with the call, and the provider refuses it when
  there's a newer one.
- **It's never unclear what happened.** Without a clear answer, the viewer looks whether it was merged, and only
  then offers to try again. The dialog stays open until that's known.
- The user's own rebase shows its new version by itself, as the changes are the same. Everyone else's waits
  for a click, like any new version.

## Trying it

`docker-compose.yml` runs it in development and tunnels it into a running system as
`dev_repos`; its header says how. [`review-test`](../review-test/README.md) is a provider with
sample data, among it 300 files with 20,000 changed lines and each kind of error.
