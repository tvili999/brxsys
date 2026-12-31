# Review provider API

How a package gives the `repos` viewer its merge requests. The viewer knows no GitLab and no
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
in a VM. If a provider answered those, an agent could read with a person's account, comment under their
name, and merge its own work. Only a person can merge. Refuse calls without a user too, with a `401`.

## Endpoints (version 1)

All are under `/review/v1/`, and take and answer JSON.

| Call | Answer |
| --- | --- |
| `GET provider` | What the provider is |
| `GET review?url=<address>` | A review |
| `GET files?url=<address>&version=<version>` | Its changed files |
| `GET commits?url=<address>&version=<version>` | Its commits |
| `GET commits/<id>?url=<address>` | One of them, with its lines counted |
| `GET commits/<id>/files?url=<address>` | The files that one changed |
| `GET discussions?url=<address>` | What was said about it, and what the user may do |
| `POST discussions?url=<address>` | The discussion that was started |
| `PUT discussions/<id>?url=<address>` with `{ "resolved": true }`, or `false` | The discussion |
| `POST discussions/<id>/comments?url=<address>` with `{ "body": "…" }`: a reply | The comment |
| `PUT discussions/<id>/comments/<id>?url=<address>` with `{ "body": "…" }`: one's own | The comment |
| `DELETE discussions/<id>/comments/<id>?url=<address>`: one's own | Nothing. With its last comment, the discussion is gone too. |
| `GET merging?url=<address>` | Whether the user can merge it, and if not, why |
| `PUT merge?url=<address>` with what to merge | How it stands after merging, as `merging` says it |
| `PUT rebase?url=<address>` with `{ "version": "…" }` | How it stands once the rebase has started, or is done |
| `GET projects?host=<address>&search=<text>` | The user's projects at one of the provider's `addresses` |
| `GET project?url=<address>` | One project, with its number of open reviews |
| `GET reviews?url=<address>&state=<state>&search=<text>&page=<page>` | A page of a project's reviews |
| `GET project/refs?url=<address>` | A project's branches and tags |
| `GET project/commits?url=<address>&from=<commit>&page=<page>` | A page of its commits |
| `GET project/commits/<id>?url=<address>` | One of them |
| `GET project/commits/<id>/files?url=<address>` | The files that one changed |

`url` is an address as people copy it, so it can go on after the review's own: `…/41/diffs?view=inline#note_7`
is the review of `…/41`. Unknown fields are ignored on both sides.

### The provider

```json
{ "name": "GitLab", "addresses": ["https://gitlab.example.com/"], "projects": true, "reviews": true, "graph": true, "discussions": true, "commits": true, "merging": true }
```

- `name` is shown as in "Open in GitLab".
- `addresses` are what the addresses it can handle start with, down to a path if the service has one
  (`https://example.com/gitlab/`). When several providers have a fitting one, the longest wins, then
  the package that comes first by name. The scheme and the port must be the same.
- `projects` is left out by a provider that can't list the user's projects. Its projects can't be favorites then.
- `reviews` is left out by one that can't list a project's reviews. The project's page says so then.
- `graph` is left out by one that can't list a project's branches and commits. The project's page has no graph then.
- `discussions` is left out by a provider that only shows changes. It's never asked for them then.
- `commits` is left out by one that can't show the changes of a single commit. The viewer only has all
  the changes together then.
- `merging` is left out by one that can't merge. The viewer has no button for it then.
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
  30 seconds while it's in sight, and offers the new changes when the version is another one.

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

### The commits

```json
{
  "version": "8c1f0f6",
  "commits": [
    {
      "id": "5b0c2d1e8f7a69483726150f4e3d2c1b0a998877",
      "author": "Anna Example",
      "created_at": "2026-05-04T08:15:00.000Z",
      "message": "Start the automation of the stage\n\nA card that enters a stage starts what the stage says.\n\nCo-authored-by: Ben Example <ben@example.com>\n",
      "added": 1,
      "removed": 1
    }
  ]
}
```

- All of them come in one answer, oldest first, so the first one is commit 1. `version` is as with the
  files.
- `id` is the whole hash. The viewer shows its first eight characters.
- `created_at` is when its author made it, in RFC 3339.
- `message` is the whole message with its title, which is its first line, as it was written. The viewer
  shows the rest as Markdown, as safely as the comments.
- `added` and `removed` are left out when only the commit by itself has them. The viewer asks for
  `commits/<id>` then, a few at a time while its list is open. That answers the same object with
  them.
- `commits/<id>/files` answers the same as `files`, with the commit's `id` as the `version`. A merge
  commit is compared with its first parent.
- The viewer may show an older version, so answer for a commit that isn't in the newest one too, as long
  as the service has it. A `404` otherwise.

### The discussions

```json
{
  "me": "Anna Example",
  "may": { "comment": true, "resolve": true },
  "base": "https://gitlab.example.com/group/project",
  "discussions": [
    {
      "id": "6a9c1750b37d",
      "place": {
        "version": "8c1f0f6",
        "old_path": "src/runner.rs",
        "new_path": "src/runner.rs",
        "lines": { "start": { "side": "old", "line": 81 }, "end": { "side": "new", "line": 81 } }
      },
      "outdated": false,
      "resolvable": true,
      "resolved": false,
      "comments": [
        {
          "id": "1126",
          "author": "Ben Example",
          "mine": false,
          "body": "What if the task **waits** on another one?",
          "created_at": "2026-05-04T09:30:00.000Z"
        }
      ]
    }
  ]
}
```

- All of them come in one answer, oldest first. The viewer asks again every 30 seconds while it's in
  sight. Leave out what the service itself notes, such as "added 2 commits".
- `me` is the name the user's comments are posted under.
- `may` is what the user may do, and the viewer offers only that. `comment` is also about changing and
  deleting their own comments, which are those with `mine`. When it's `false`, `why_not` says why in a
  sentence.
- `base` goes before the relative addresses in the comments.
- `place` is left out for a discussion on the whole review, and its `lines` for one on a whole file.
  Both ends of `lines` are the same for a single line. A line is named by its number on a side: `old`
  for a removed one, `new` for an added one. One that didn't change can be named on either.
- `outdated` means that `place` is in an older version, as the service didn't bring it to the newest one:
  mostly because its lines changed since. The viewer asks for the `files` of that version to show the
  lines it was about. Otherwise `place` is in the newest version. When the service doesn't say which
  version the lines are of, leave them out.
- `resolvable` is `false` for a comment that nobody can resolve.
- `body` is Markdown. The viewer shows no HTML from it, and no images, only links to them.

A new one says where it is and its text:

```json
{
  "place": {
    "version": "8c1f0f6",
    "old_path": "src/runner.rs",
    "new_path": "src/runner.rs",
    "lines": { "start": { "side": "new", "line": 81 }, "end": { "side": "new", "line": 81 } }
  },
  "body": "Log it when there’s nothing to start."
}
```

- `version` is the one the user saw, which may not be the newest any more. It still goes there.
- **Never carry out a comment twice.** Try again only what the service surely didn't do. When that isn't
  known, answer an error with `unsure`: the viewer then looks whether the comment is there.
- Both `POST`s come with a `key` in the query, a new one each time the user sends something. Browsers send
  a request again by themselves when the connection ends before the answer. So when a key was there
  already, don't carry it out: answer an error with `unsure`. A key whose comment surely wasn't written
  can come again. Refuse a `POST` without a key, with a `400`.

### Merging

```json
{
  "version": "8c1f0f6",
  "state": "open",
  "me": "Anna Example",
  "may_merge": true,
  "blocked": { "why": "other", "said": "An approval is missing." },
  "pipeline": { "state": "passed", "url": "https://gitlab.example.com/group/project/-/pipelines/7" },
  "behind": 0,
  "delete_branch": { "on": true, "fixed": false },
  "squash": { "on": false, "fixed": true }
}
```

- `version` and `state` are the review's, as they are now. `me` is the name it's merged under.
- `may_merge` is whether the user's account may merge into that branch at all. There's no button otherwise.
- `blocked` is left out when it can be merged now, and when it isn't open. Its `why` is one of these:

| `why` | | What the viewer does |
| --- | --- | --- |
| `behind` | It has to be rebased first | Offers that, with the number in `behind` |
| `rebasing` | A rebase is running | Asks again every few seconds |
| `checking` | The service doesn't know yet | Asks again every few seconds |
| `pipeline_running` | The pipeline has to pass, and runs | Asks again every few seconds |
| `pipeline_failed` | The pipeline has to pass, and failed | Links to the `url` of `pipeline` |
| `conflicts`, `draft` | | Says so |
| `other` | Anything else | Shows `said`, a sentence, which this one needs |

- A reason that the provider doesn't know is `other` too, with a sentence that says to look at the service.
  **Never leave out `blocked` when it isn't sure that it can be merged.**
- `pipeline` is the newest one's `state`, `running`, `passed` or `failed`, also when it doesn't have to pass.
  `behind` is how many commits of the target branch it lacks. The viewer says both before merging. Leave
  out what isn't known.
- `delete_branch` and `squash` are what the user can choose. `on` is what the review and its project have. With
  `fixed`, the project decides, and it can't be changed.
- `merged` is there once it's merged: `{ "by": "Anna Example", "at": "2026-05-04T10:00:00.000Z" }`.
- `failed` is the service's reason why the last rebase or merge didn't work, as long as it says it.

What to merge:

```json
{ "version": "8c1f0f6", "delete_branch": true, "squash": false }
```

- **Merge only the `version` that's asked for**, which is the one the user saw. When the review has another
  one, or gets it meanwhile, do nothing, and answer a `409` with `"outdated": true`. The service has to
  check it too, as in GitLab with `sha`. A rebase is only for its `version` too.
- When it's merged already, answer how it stands. So a request that the browser repeats does no harm, and there's
  no `key`.
- When it isn't known whether it was merged, answer an error with `unsure`. The viewer then asks for `merging`
  before it offers to try again.
- A rebase can go on after its answer, with `rebasing` as the `why`. How it went is a new `version`, or the
  reason in `failed`.

### The projects

```json
{
  "projects": [
    {
      "name": "shop",
      "group": "example/web",
      "url": "https://gitlab.example.com/example/web/shop",
      "active_at": "2026-05-04T09:30:00.000Z"
    }
  ],
  "more": true
}
```

- `host` is one of the provider's `addresses`, exactly as it says it. The page asks for each by itself, so
  that one that's down, slow or not connected holds up none of the others. Its problem is an error answer,
  as everywhere.
- They're the ones the user works on, not everything they could see, the most recently active first.
- `search` is what the user typed, and is left out without anything. Look for it in the names and the
  groups.
- `more` says that there are others, which the user can find with a search. About 100 are enough.

One of them, by its address:

```json
{
  "name": "shop",
  "group": "example/web",
  "url": "https://gitlab.example.com/example/web/shop",
  "active_at": "2026-05-04T09:30:00.000Z",
  "open_reviews": 8
}
```

- **`url` is what the project is known by**, so it has one form, without a slash at its end. When
  the project was renamed or moved, answer for its former address too, with the new one in `url`. The
  favorite follows it.
- `group` is where the project is, and can be empty.
- `active_at` is when something last happened in it, in RFC 3339. `open_reviews` counts the open ones,
  drafts too. Leave out what isn't known.
- A project that isn't there, or that the user can't see, is a `404`.

### A project's reviews

```json
{
  "reviews": [
    {
      "title": "Run a stage's automation when a card enters it",
      "number": "!41",
      "state": "open",
      "author": "Anna Example",
      "source_branch": "34-run-on-card",
      "target_branch": "main",
      "url": "https://gitlab.example.com/group/project/-/merge_requests/41",
      "updated_at": "2026-05-04T09:30:00.000Z",
      "comments": 7
    }
  ],
  "next": "2"
}
```

- `url` is the project's address, also a former one, as with `project`.
- `state` is `open`, `merged` or `closed`. The drafts are among the open ones, with `draft` as their own `state`.
- The one that changed last comes first. `updated_at` says when that was, in RFC 3339.
- `search` is what the user typed, and is left out without anything. The service does the search, in whatever it
  looks through.
- `next` is there when there are more. It's opaque to the page, which sends it back as `page` to get them. About 50
  at a time are enough, and never more than 100.
- `url` of each review is the same as when it's asked for by itself. The page finds the review's tasks by it.
- `comments` counts what people wrote. Leave it out when it isn't known.
- `from_fork` is `true` when the `source_branch` is in another project, and left out otherwise. The graph shows a
  review only at a branch of the project itself.

### A project's graph

Its branches and tags, each with the commit it's at:

```json
{
  "default_branch": "main",
  "branches": [
    { "name": "34-run-on-card", "commit": "5b0c2d1e8f7a69483726150f4e3d2c1b0a998877" },
    { "name": "main", "commit": "c1b0a99887766554433221100ffeeddccbbaa998" }
  ],
  "tags": [{ "name": "v1.0.0", "commit": "c1b0a99887766554433221100ffeeddccbbaa998" }]
}
```

- `url` is the project's address, also a former one, as with `project`. So it is for all of these.
- All of them come in one answer. The page asks again every 30 seconds while the graph is in sight, and asks for
  the commits again only when something here is another one.
- `default_branch` is left out when there's none, as in an empty repository, which has no branches either.
- A tag's `commit` is the commit it leads to, not the tag's own object.

Its commits:

```json
{
  "commits": [
    {
      "id": "5b0c2d1e8f7a69483726150f4e3d2c1b0a998877",
      "parents": ["c1b0a99887766554433221100ffeeddccbbaa998"],
      "author": "Anna Example",
      "created_at": "2026-05-04T08:15:00.000Z",
      "message": "Start the automation of the stage\n\nA card that enters a stage starts what the stage says.\n",
      "url": "https://gitlab.example.com/group/project/-/commit/5b0c2d1e8f7a69483726150f4e3d2c1b0a998877"
    }
  ],
  "next": "2"
}
```

- They're those of all the branches and tags. With `from`, the whole hash of a commit, they're that one and all
  that it's built on.
- **No parent comes before its child**, also not on another page. Among those, the newest come first.
- `parents` are whole hashes, and the first one is what a merge was made on. A root commit has none.
- The other fields are as in a review's commits, and `url` is the commit's page for people. `added` and `removed` can be left out:
  the page counts them in the files.
- Commits that are on no branch and no tag can be among them. The page leaves them out: it keeps a commit that a
  branch or a tag is at, and the parents of those it kept.
- `next` is as with the reviews. About 100 at a time are enough.
- **When the list changed so that `page` doesn't go on where the last one ended**, as after a push, answer a `409` with
  `"outdated": true`. The page then starts again, so that nothing is there twice or left out.
- `project/commits/<id>` answers one of the `commits`, and its `files` are as in `commits/<id>/files`.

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
| `409` with `outdated` | There's a newer version than the one to merge or rebase. Nothing was done. | Offers to show that one |
| `409` with `outdated`, for a page of commits | The list isn't the one that the page belongs to any more | Reads it from the start |
| Any other | | Shows the sentence, with a retry |

When a comment or another change fails, its text stays in the viewer and can be sent again. With
`"unsure": true` in the error, or without an answer, the viewer first asks for the discussions, to see
whether it was carried out anyway. After merging and rebasing it asks for `merging`.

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
| Commits | `GET …/merge_requests/:iid/commits`, or those in `GET …/versions/:id`. Both are newest first. | `GET …/pulls/:number/commits`, oldest first and at most 250 |
| A commit's `id`, `author` | `id`, `author_name` | `sha`, `commit.author.name` |
| Its `created_at`, `message` | `authored_date`, `message` | `commit.author.date`, `commit.message` |
| Its `added`, `removed` | `stats` of `GET …/repository/commits/:sha`. The lists don't have it. | `stats` of `GET …/commits/:ref`. The list doesn't have it. |
| A commit's files | `GET …/repository/commits/:sha/diff` with `unidiff`, all pages | `files` of `GET …/commits/:ref`, all pages, at most 3000 |
| A discussion | `GET …/discussions`, without the notes that are `system` | A thread of `GET …/pulls/:number/comments`, by `in_reply_to_id`. On the whole one: a comment of `GET …/issues/:number/comments`. |
| `place` | `position`. A line that didn't change needs both its numbers there, which the provider finds in the diff. | `path`, `commit_id`, `side` and `line`, and `start_side` and `start_line` for several: `LEFT` is `old`, `RIGHT` is `new` |
| `outdated` | The commits in `position` aren't those in `diff_refs` | `line` is `null`. The place is in `original_line` and `original_commit_id`. |
| `resolved`, resolving | `resolved` of its notes, `PUT …/discussions/:id` | Only in GraphQL: `reviewThreads` with `isResolved`, `resolveReviewThread` |
| `may.comment` | Not in an archived project. When `discussion_locked`, only members. | Not in an archived repository. When `locked`, only collaborators. |
| `may.resolve` | Developers, and who opened it | `viewerCanResolve` of a thread, in GraphQL |
| `may_merge` | `user.can_merge` | `permissions.push` of the repository |
| `blocked` | `detailed_merge_status`, and `rebase_in_progress` | `mergeable_state`: `behind`, `dirty` is `conflicts`, `draft`, `unknown` is `checking`. `blocked` is `other`, or about the pipeline. |
| `pipeline` | `head_pipeline` | `GET …/commits/:ref/check-runs` and `…/status` of the last commit |
| `behind` | `diverged_commits_count` | `behind_by` of `GET …/compare/:base...:head` |
| `delete_branch` | `force_remove_source_branch`, and `should_remove_source_branch` of the call | `delete_branch_on_merge` of the repository, which is `fixed` when it's on. Otherwise delete the branch with a call of its own. |
| `squash` | `squash`, and the project's `squash_option` | `allow_squash_merge` and `allow_merge_commit`: `fixed` with only one of them |
| `merged` | `merge_user`, `merged_at` | `merged_by.login`, `merged_at` |
| Merging | `PUT …/merge_requests/:iid/merge` with `sha` | `PUT …/pulls/:number/merge` with `sha`. A `409` is `outdated`. |
| Rebasing | `PUT …/merge_requests/:iid/rebase`. `merge_error` is `failed`. | `PUT …/pulls/:number/update-branch` with `expected_head_sha`, which merges the target branch instead |
| `base` | The project's `web_url` | `https://github.com` |
| The user's projects | `GET /projects` with `membership`, `order_by=last_activity_at`, `search` and `search_namespaces` | `GET /user/repos` with `sort=pushed`. It has no search, so filter all its pages, or use `GET /search/repositories` with `user:` and `org:`. |
| A project's `name`, `group` | `name`, `namespace.full_path` | `name`, `owner.login` |
| Its `url` | The instance's address and `path_with_namespace` | `html_url` |
| Its `active_at` | `last_activity_at` | `pushed_at` |
| Its `open_reviews` | `X-Total` of `GET …/merge_requests?state=opened&per_page=1` | `total_count` of `GET /search/issues?q=repo:… is:pr is:open`. `open_issues_count` counts the issues too. |
| A project's reviews | `GET …/merge_requests` with `state`, `search`, `order_by=updated_at` and `page` | `search` in GraphQL, with `repo:… is:pr sort:updated-desc` and `is:open`, `is:merged` or `is:closed is:unmerged`. `GET …/pulls` has no search, and can't list only the merged ones. |
| `next` | `X-Next-Page` | `pageInfo.endCursor` |
| Its `comments` | `user_notes_count` | `totalCommentsCount` |
| Its `from_fork` | `source_project_id` isn't `target_project_id` | `isCrossRepository` |
| Branches and tags | `GET …/repository/branches` and `…/tags`, all pages, with their `commit.id` | `refs` in GraphQL with `refs/heads/` and `refs/tags/`, all pages. The `target` of an annotated tag has the commit as its own `target`. |
| `default_branch` | The branch with `default` | `default_branch` of the repository |
| A project's commits | `GET …/repository/commits` with `order=topo`, and `all=true` or `ref_name`. With `all` there are some that are on no branch, such as trial merges. | `GET …/commits` with `sha` for `from`. There's no list for all the branches: merge the `history` of each one in GraphQL, each commit once, by date and with no parent before its child. |
| Their `parents`, `url` | `parent_ids`, and `…/-/commit/:sha` of the project | `parents[].sha`, `html_url` |
| A former address | Redirects to the project by its id | Redirects to the repository by its id |
