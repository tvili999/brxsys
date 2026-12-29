# Merge requests

Shows a merge request's changed files in a tree, and their changes. It only shows: there's no
commenting yet. It knows no GitLab and no GitHub: a merge request comes from a provider package, found by
its label, and the contract of those is in [`provider-api`](provider-api/README.md).

- **In a task of the kanban**, as the tab "MR" of tasks that have `mr` metadata: the merge request's
  whole address, e.g. `https://gitlab.example.com/group/project/-/merge_requests/41`.
- **On its own page**, by typing the address. The page's address has it after the `#`, so it can be linked.

The page asks the providers from the browser, as the signed-in user. The backend only serves the
page and lists the tab.

## Where things are in `frontend/src`

| | |
|---|---|
| `open.ts`, `contract.ts` | Choosing the provider of an address, asking it, and checking what it answers |
| `diff.ts`, `tree.ts`, `files.ts` | Reading diffs, building the tree, and what's shown of each file |
| `use*.ts` | What the views show and do: the merge request, its files, the tree and the layout |
| `Lines.tsx` | The lines. All have the same height, so only those near the window are drawn. The browser's own search finds only those. |

## Trying it

`docker-compose.yml` runs it in development and tunnels it into a running system as
`dev_merge-requests`; its header says how. [`review-test`](../review-test/README.md) is a provider with
sample data, among it 300 files with 20,000 changed lines and each kind of error.
