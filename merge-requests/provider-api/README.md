# Review provider API

How a package gives the `merge-requests` viewer its merge requests. The viewer knows no GitLab and no
GitHub: it shows what a provider answers. The contract calls a merge request (or a pull request) a
*review*. The Rust types and constants are in this crate (`brxsys-review-provider-api`).

`review-test` is a small provider with sample data, to copy and to try the viewer with.
`review-gitlab` is the one for GitLab.

## Being found

Set the label `brxsys.review-provider` to `"1"` (the API version, `VERSION`) in the package's
`manifest.json`:

```json
"labels": { "brxsys.review-provider": "1" }
```

The viewer asks the system for the packages with that label each time it opens an address, and each of
them for the addresses it can handle.

## Who calls

**The viewer's page calls the provider from the browser, with the signed-in user's own token for the
provider's package.** The calls come through the system's proxy, with the user's id in
`X-Brxsys-User`. Answer with what that user may see, using their account.

**Refuse calls with `X-Brxsys-For-User`, with a `403`.** The system sets it when a package makes a call
for a user, which any package can do, and so can anything that has a package's key, such as an agent
in a VM. If a provider answered those, an agent could read with a person's account, and later comment
under their name. Refuse calls without a user too, with a `401`.

## Endpoints (version 1)

All are `GET` under `/review/v1/`, and answer JSON.

| Path | Answer |
| --- | --- |
| `/review/v1/provider` | What the provider is |
| `/review/v1/review?url=<address>` | A review |
| `/review/v1/files?url=<address>&version=<version>` | Its changed files |

`url` is an address as people copy it, so it can go on after the review's own: `…/41/diffs?view=inline#note_7`
is the review of `…/41`. Unknown fields are ignored on both sides.

### The provider

```json
{ "name": "GitLab", "addresses": ["https://gitlab.example.com/"] }
```

- `name` is shown as in "Open in GitLab".
- `addresses` are what the addresses it can handle start with, down to a path if the service has one
  (`https://example.com/gitlab/`). When several providers have a fitting one, the longest wins, then
  the package that comes first by name. The scheme and the port must be the same.
- Answer within 10 seconds from what the provider knows, without asking its service. It needs no
  connected account.

### A review

```json
{
  "title": "Run a stage's automation when a card enters it",
  "number": "!41",
  "state": "open",
  "author": "Anna Example",
  "source_branch": "34-run-on-card",
  "target_branch": "main",
  "url": "https://gitlab.example.com/group/project/-/merge_requests/41",
  "version": "8c1f0f6"
}
```

- `state` is `open`, `draft`, `merged` or `closed`. A draft that's merged or closed is that.
- `url` is its page for people, with `http` or `https`.
- `version` names the changes, and is opaque to the viewer. The viewer asks for the review again every
  minute while it's open, and offers the new changes when the version is another one.

### The files

```json
{
  "version": "8c1f0f6",
  "files": [
    {
      "old_path": "src/runner.rs",
      "new_path": "src/runner.rs",
      "change": "changed",
      "added": 1,
      "removed": 1,
      "diff": "@@ -80,2 +80,2 @@ impl Runner {\n     self.stop_runs(task.id).await?;\n-    self.notify(card).await\n+    self.start(card).await\n",
      "generated": false
    },
    {
      "old_path": "docs/board.png",
      "new_path": "docs/board.png",
      "change": "added",
      "no_diff": "binary",
      "generated": false
    }
  ],
  "incomplete": false
}
```

- All of them come in one answer, within 60 seconds. Their order doesn't matter.
- `version` is the review's. A provider that no longer has that one answers the newest, and says which
  it is.
- `change` is `added`, `deleted`, `renamed` (also when lines changed too) or `changed`. `old_path` and
  `new_path` are the same unless it was renamed.
- `diff` is in unified format, from the first `@@`. What's before that is ignored. It's empty when no
  line changed: an empty file, or one that was only renamed.
- `no_diff` says why there's no `diff`: `binary` or `too_large`. The viewer links to the review's page
  instead.
- `added` and `removed` are lines, left out when they aren't known.
- `generated` files start folded. Leave it out if the service doesn't say.
- `incomplete` is `true` when there are more files than the provider can give.

### Errors

Any status that isn't a success, with a sentence that the viewer shows:

```json
{ "error": "Connect your account at gitlab.example.com first.", "connect": "/connect?to=gitlab.example.com" }
```

| Status | When | What the viewer does |
| --- | --- | --- |
| `403` with `connect` | The user has to connect an account first, or again | Shows that page (below) |
| `404` | It isn't there, or the user can't see it. Don't tell which. | Says so |
| `400` | The address isn't one of a review | Says so |
| `502`, `503`, `504` | The service can't be reached, or answers nonsense | Says so, with a retry |
| Any other | | Shows the sentence, with a retry |

## The page to connect an account

`connect` is a path in the provider's package, starting with `/`. The viewer shows it in an iframe in
its own place, so it's also in the tab of a task. It fills that place: center what's on it, and let it
scroll. Its background shows, so use the kit's `--bx-surface-2`.

- It gets the user's token for the provider's package with the handshake of
  [`@brxsys/client`](../../client/README.md) (`createSession`).
- Once the account is connected, it says so, and the viewer goes on by itself:

```js
window.parent.postMessage({ type: 'brxsys-review:connected' }, location.origin)
```

The viewer takes the message only from the iframe it shows, on the system's origin.

## In GitLab and in GitHub

| Here | GitLab | GitHub |
| --- | --- | --- |
| Review | Merge request | Pull request |
| `addresses` | The instance's address | `https://github.com/`, or an Enterprise server's |
| `number` | `!` and `iid` | `#` and `number` |
| `state` | `state`: `opened` and `locked` are `open`, or `draft` with `draft` | `state`: `open`, or `draft` with `draft`. `closed` is `merged` with `merged_at`. |
| `author` | `author.name` | `user.login` |
| `source_branch`, `target_branch` | The same names | `head.ref`, `base.ref`. From a fork, `head.label`. |
| `url` | `web_url` | `html_url` |
| `version` | `diff_refs`: its three commits | `base.sha` and `head.sha` |
| Files | `GET …/versions/:id` or `…/diffs`, with `unidiff` | `GET …/pulls/:number/files`, all pages |
| `change` | `new_file`, `deleted_file`, `renamed_file` | `status`: `removed` is `deleted`, `copied` is `added` |
| `added`, `removed` | Counted in the diff | `additions`, `deletions` |
| `diff` | `diff` | `patch` |
| `no_diff` | `too_large` and `collapsed` are `too_large`. The `diff` of a `binary` is `Binary files … differ`. | Without a `patch`: `too_large` if it has `changes`, otherwise `binary` |
| `generated` | `generated_file` | Not told |
| `incomplete` | The instance's limit of files | Over 3000 files |
