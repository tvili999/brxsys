# Mock GitLab

A stand-in for GitLab, for developing and testing what talks to its API for projects, merge requests
and commits. Nothing in
this repo is ever tested against a real GitLab. It's not a package and isn't installed anywhere. All
its data is made up and in memory: a restart brings back the sample data.

## Running it

```sh
cd mock-gitlab && docker compose up -d --build
```

It needs the `brxsys` network of the other dev setups (`docker network create brxsys`, once). From
this machine it's at http://localhost:8929, and from the containers on that network at
`http://mock-gitlab:8929`. With a Rust toolchain, `cargo run` does the same without Docker.
A crate's own tests can run it too, with `router` of the library.

```sh
curl -H 'PRIVATE-TOKEN: mock-anna' http://localhost:8929/api/v4/user
```

| Variable | Default | |
|---|---|---|
| `EXTERNAL_URL` | `http://localhost:8929` | The address in the links it answers with. With a path (`http://localhost:8929/gitlab`), everything is under that path, as in a GitLab that shares its host. |
| `LISTEN_ADDR` | `0.0.0.0:8929` | |

## The page

http://localhost:8929 shows the merge requests with their discussions at their lines, in each version,
every request that arrived and whose it was, and the users with their tokens. New versions are pushed
there, pipelines end, merge requests get conflicts, failures switched on and off, and the sample data brought back. It follows what clients do by
itself, and the `web_url`s in the API's answers lead to it.

## Users and tokens

| Token | User | |
|---|---|---|
| `mock-anna` | anna | `api`: reads, comments and merges |
| `mock-anna-read` | anna | `read_api`: can't comment or merge |
| `mock-anna-user` | anna | `read_user`: only reads the user |
| `mock-anna-expired` | anna | Expired |
| `mock-anna-revoked` | anna | Revoked |
| `mock-ben` | ben | `api` |
| `mock-cara` | cara | `api` |

A token is taken from the `PRIVATE-TOKEN` header, from `Authorization: Bearer`, or from the
`private_token` parameter. Anything else is a wrong one.

## Projects and merge requests

| Project | Who sees it | Merge requests |
|---|---|---|
| `example/platform/web/shop` (101) | anna (maintainer), ben (developer) | `!1` has every kind of change, in two versions, and every kind of discussion. `!2` is empty. `!3` is very large: 320 files, one `too_large` and the last ones `collapsed`, with 130 discussions. `!4` is merged. `!5` has every kind of commit message. `!6` is closed. |
| `example/platform/api` (102) | ben | `!1` is a draft |
| `example/handbook` (103) | Everyone, also without a token | `!1` has texts that are easy to show wrong. `!2` is locked: only anna can comment. |
| `example/platform/monorepo` (104) | anna, ben | 345 of them, opened, closed and merged |
| `example/platform/empty` (105) | anna (maintainer), ben | None: its repository is empty |
| `example/notes` (106) | cara | None |
| `example/libraries/…` (201 to 224) | anna (maintainer), ben | None. They're there for a second page of projects. |
| `example/platform/payments` (107) | anna (maintainer), ben (developer) | One for each reason not to merge, as below. Only anna may merge them. |
| `example/platform/invoices` (108) | anna (developer), ben (maintainer) | `!1` and `!2` are ready, and only ben may merge them |

How a project merges, and who may do it:

| Project | `merge_method` | `squash_option` | Deletes the branch | Who may merge |
|---|---|---|---|---|
| payments | `rebase_merge` | `default_off` | yes | Maintainers |
| invoices | `ff` | `default_on` | no | Maintainers |
| handbook | `merge` | `always` | yes | Developers |
| monorepo | `merge` | `never` | yes | Developers |
| The others | `merge` | `default_off` | yes | Developers |

Payments only merges when the pipeline passed and all discussions are resolved. Its merge requests:

| | `detailed_merge_status` | |
|---|---|---|
| `!1` | `mergeable` | |
| `!2` | `need_rebase` | 2 commits behind `main` |
| `!3` | `ci_still_running` | |
| `!4` | `ci_must_pass` | The pipeline failed |
| `!5` | `conflict` | `main` changed the same file, and it's behind too |
| `!6` | `draft_status` | |
| `!7` | `discussions_not_resolved` | |

The others are `not_open` when they're closed or merged, and `commits_status` without any commits (the
shop's `!2`). When there are several reasons, it's the first of: `not_open`, `draft_status`,
`commits_status`, `discussions_not_resolved`, `conflict`, `need_rebase`, and the pipeline's.

### Commits

Each project has a history that fits its merge requests: their commits are on their source branch, and
the changes of these together are the merge request's. The default branch is always `main`.

| Where | What |
|---|---|
| shop, `main` | Merge commits, one of a branch that's deleted (`search`), a commit whose author isn't its committer, and authors without an account |
| shop, `feature-5` | Every kind of message: only a title, Markdown, lines wrapped by hand, trailers, HTML, none at all, one without a title, and a very long one. By three people, on several days. |
| shop, `feature-5-examples` | Starts from `feature-5` and not from `main` |
| shop, `clock-that-is-behind` | A commit that's older than its parent, so with `all=true` only `order=topo` has them the right way round |
| shop, `v0.1.0` and `v1.0.0` | Tags without and with a message of their own |
| monorepo | Over 1,000 commits on `main`, and over 100 branches |

Every open merge request that changes something also has a trial merge into `main`, as GitLab makes
them. **These commits are on no branch and no tag**, and only `all=true` lists them.

## The API

Under `/api/v4`, by [GitLab's documentation](https://docs.gitlab.com/api/rest/). Only what's here
exists, and the rest is a 404.

| Endpoint | |
|---|---|
| `GET /version`, `GET /user` | |
| `GET /personal_access_tokens/self` | The token of the request: its scopes and when it expires |
| `GET /projects` | In pages, only what the user may see. `membership`, `search` (in the name and the description, and with `search_namespaces` in the groups too), `simple`, `sort`, and `order_by` with `created_at`, `id`, `name`, `path`, `updated_at` or `last_activity_at`. Without a token always `simple`. |
| `GET /projects/:id` | With the user's `permissions`, and how it merges: `merge_method`, `squash_option`, `remove_source_branch_after_merge`, `only_allow_merge_if_pipeline_succeeds` and `only_allow_merge_if_all_discussions_are_resolved` |
| `GET /projects/:id/repository/branches`, `GET …/tags` | In pages |
| `GET /projects/:id/repository/commits` | In pages. `ref_name` (a branch, a tag or a commit), `all`, and `order=topo`, where no parent comes before its child. |
| `GET …/repository/commits/:sha` | Also by the name of a branch or a tag. With `stats`. |
| `GET …/repository/commits/:sha/diff` | In pages, with `unidiff`. A merge commit is compared with its first parent. |
| `GET /projects/:id/merge_requests` | In pages. `state`, `search` (in the title and the description), `source_branch`, `sort`, and `order_by` with `created_at`, `updated_at` or `title`. |
| `GET /projects/:id/merge_requests/:iid` | With `detailed_merge_status`, `has_conflicts`, `head_pipeline`, `user.can_merge`, `squash`, `force_remove_source_branch`, `merged_at` and `merge_user`. `include_diverged_commits_count` adds `diverged_commits_count`, and `include_rebase_in_progress` adds `rebase_in_progress`. `merge_error` says why a rebase failed. |
| `PUT …/merge_requests/:iid/merge` | With `sha`, `squash` and `should_remove_source_branch`, see below |
| `PUT …/merge_requests/:iid/rebase` | See below |
| `GET …/merge_requests/:iid/commits` | In pages, the newest first |
| `GET …/versions`, `GET …/versions/:version_id` | With `unidiff` |
| `GET …/diffs` | In pages, with `unidiff` |
| `GET …/discussions`, `GET …/discussions/:id` | In pages |
| `POST …/discussions` | On the merge request, or on a place in its changes with `position` |
| `POST …/discussions/:id/notes` | A reply |
| `PUT …/discussions/:id` | `resolved`, by a developer or who opened the merge request |
| `PUT …/discussions/:id/notes/:note_id` | `body` of one's own note, or `resolved` |
| `DELETE …/discussions/:id/notes/:note_id` | One's own note. Maintainers can change everyone's. |

What a client may not expect, and GitLab does too:

- A list of commits has no `X-Total` and no `X-Total-Pages`, and its `Link` has no `last`. When its
  last page is full, there's an empty one after it.
- The commits of a merge request and of its versions have empty `parent_ids`, and no commit in a list
  has `stats`.
- A merge request in a list lacks some fields that it has by itself, such as `diff_refs`.
- A commit without a message has the title `No commit message`.
- `generated_file` is always `null` in the diff of a commit.

Unlike in GitLab, a merge request has conflicts as soon as `main` changed one of its files too, wherever
in the file that is.

Parameters can be JSON, a form (also multipart) or in the address, e.g. `position[new_line]=3`.

Every answer has the `RateLimit-*` headers. A user can send 7200 requests in an hour, and then gets a
429 with `Retry-After`.

### Merging

```sh
curl -X PUT -H 'PRIVATE-TOKEN: mock-anna' -H 'Content-Type: application/json' \
  http://localhost:8929/api/v4/projects/107/merge_requests/1/merge -d '{"sha": "…", "squash": true}'
```

It moves `main` as the project's `merge_method` says, and answers with the merge request:

| `merge_method` | |
|---|---|
| `merge` | A merge commit, also when the branch is behind |
| `rebase_merge` | A merge commit, but never of a branch that's behind |
| `ff` | No merge commit: `main` moves to the branch's newest commit |

Squashing makes one commit of several first, unless `squash_option` is `never`. With `always` it's done
whatever is sent. Without `should_remove_source_branch`, the project decides about the branch.

After it, the other merge requests of a project with `rebase_merge` or `ff` are behind, and `need_rebase`.

It's refused like this, and by the first that applies:

| Status | `message` | |
|---|---|---|
| 401 | `401 Unauthorized` | The user may not merge. It's a 401 and not a 403, also with a good token. |
| 405 | `405 Method Not Allowed` | The `detailed_merge_status` isn't `mergeable`, also when it's merged already |
| 409 | `SHA does not match HEAD of source branch: …` | `sha` isn't the newest commit of the branch |

So where the pipeline has to pass, a push first gives a 405 because the new one runs, and not a 409. A
token that may only read gets a 403, `insufficient_scope`.

### Rebasing

`PUT …/merge_requests/:iid/rebase` answers at once with a 202 and `{"rebase_in_progress": true}`. A second
later it's done, and only the merge request says how it went:

- It has a new version whose commits start from the newest one of `main`, and a new pipeline if it had
  one, which runs until it's told how it ends. Comments stay at their lines.
- Or nothing changed, and `merge_error` has the reason: `Rebase failed: Rebase locally, resolve all
  conflicts, then push the branch.` The next rebase or push takes it back.

One that isn't behind stays as it is. Every developer can rebase, also who may not merge. The others get
a `403 Forbidden - Cannot push to source branch`, and it's a 403 too when the branch was deleted. While
one runs, and when the merge request isn't open, it's a 409.

### Commenting on a line

```sh
curl -H 'PRIVATE-TOKEN: mock-ben' -H 'Content-Type: application/json' \
  http://localhost:8929/api/v4/projects/101/merge_requests/1/discussions -d '{
    "body": "On an added line",
    "position": {
      "position_type": "text",
      "base_sha": "…", "start_sha": "…", "head_sha": "…",
      "old_path": "src/basket/summary.ts", "new_path": "src/basket/summary.ts",
      "new_line": 9
    }
  }'
```

The three commits are the merge request's `diff_refs`, or those of one of its versions. Which line
numbers it needs depends on the line:

| Line | `old_line` | `new_line` |
|---|---|---|
| Added | | yes |
| Removed | yes | |
| Unchanged, also where the diff doesn't show it | yes | yes |

Anything else, such as only one number for an unchanged line, is refused with the 400 GitLab gives:
`Note {:line_code=>["can't be blank", "must be a valid line code"]}`. A comment on several lines has
a `line_range` too, with the `line_code` or the numbers of its `start` and `end`. The mock also
refuses one whose ends aren't lines of the file or are the wrong way round, so that a mistake there
is noticed.

## Changing it from a test

Under `/mock`, without a token. The bodies are JSON.

| Endpoint | |
|---|---|
| `POST /mock/reset` | Everything is as it was at the start |
| `GET /mock/requests`, `DELETE /mock/requests` | The newest 500 requests to the API: whose token they came with (never the token itself), their body and their answer |
| `GET /mock/failures`, `POST /mock/failures` | The failures that are on, and switching one on |
| `DELETE /mock/failures/:id`, `DELETE /mock/failures` | Switching one or all of them off |
| `POST /mock/projects` with `{ "count": 1000 }` | So many more projects, all of them empty, with every user as a developer |
| `PUT /mock/projects/:id` with `{ "path": "example/new-name" }` | Renames or moves the project. As in GitLab, reading it by its former address redirects to it by its id. |
| `POST /mock/projects/:id/merge_requests/:iid/push` | A new version, with its commit |
| `PUT /mock/projects/:id/merge_requests/:iid` | What keeps it from being merged, see below |

A push makes a new commit on the source branch, which everything that shows commits has right away.

Without anything in its body (`{}`), a push puts a line at the top of the first file. Its comments
move along with their lines. A comment whose line changes is outdated: it stays at the version it was
on, so its `head_sha` isn't the merge request's any more. What a push changes can be said:

```json
{
  "files": { "docs/new.md": "The whole text\n", "src/basket/delivery.ts": null },
  "change_lines": [{ "path": "src/basket/summary.ts", "new_line": 9 }]
}
```

`null` deletes a file. A removed line is named by its `old_line`, and comes back.

When the newest version has a pipeline, a push starts a new one. It runs until it's told how it ends.

### Keeping a merge request from being merged

```sh
curl -X PUT http://localhost:8929/mock/projects/107/merge_requests/3 \
  -H 'Content-Type: application/json' -d '{"pipeline": "success"}'
```

| Field | |
|---|---|
| `pipeline` | `running`, `success` or `failed`: the pipeline of the newest version, which starts to have one if it had none |
| `conflicts` | `true` gives it conflicts, and `false` takes those back. Conflicts that are really there stay. |
| `detailed_merge_status` | Any other reason not to merge, e.g. `not_approved`, `checking`, or one that no client knows. `null` takes it back. |

What isn't sent stays as it is, and so does all of it after a push, apart from the pipeline.

### Failures

```sh
curl http://localhost:8929/mock/failures -H 'Content-Type: application/json' \
  -d '{"kind": "error", "status": 500, "path": "/discussions", "times": 2}'
```

| `kind` | |
|---|---|
| `error` | Answers with `status`, without carrying out the request. 502 to 504 are a page and not JSON, as from the server in front of GitLab. |
| `no_answer` | Never answers, and doesn't carry out the request |
| `delay` | Carries out the request, and answers `seconds` later. So a client that stops waiting has commented or merged without knowing it. |
| `rate_limit` | Only `limit` requests (0 by default) in `seconds` (60 by default), and 429 for the others |

By default a failure is for every request, until it's switched off. `method`, `path` (a part of it)
and `user` (a username) narrow it, and with `times` it switches itself off after that many requests.
Several can be on at once. For a GitLab that's down, stop the container.
