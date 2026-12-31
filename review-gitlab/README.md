# Review GitLab

Merge requests from GitLab, for the [`repos`](../repos/README.md) viewer. It's a review
provider: the contract is in [`repos/provider-api`](../repos/provider-api/README.md).

- **The servers** are on the package's settings page, with a name and an address each. The system
  has no admin role, so every signed-in user can change them.
- **The accounts** are each user's own: a personal access token for each server, with the `api` scope.
  The viewer shows the page to connect one when it's needed. They can be replaced and removed in the
  settings.

There's no proxy setting. That brxsys's machine reaches a server, also one behind a VPN, is up to its
network.

## What it reads

The merge request, its `versions` and its `diffs`, with all their pages. A version that isn't the newest,
or that stopped being it meanwhile, is read from `versions/:id`. Files that GitLab leaves out as
`too_large` or `collapsed` are passed on as too large.

The commits are in `commits`, and those of an older version in `versions/:id`. Neither says how many
lines a commit added and removed, so the viewer asks for one commit at a time, which has its `stats`. A
commit's files are its `diff`. It's asked for only by its whole hash, as GitLab would take the name of a
branch too.

The user's projects are those they're a member of, the 100 most recently active ones that fit the search.
How many merge requests a project has open is in the `X-Total` of a list of one. GitLab leaves it out
over 10,000, and refuses the list where merge requests are switched off, and then the number isn't given.

A project's merge requests come 50 at a time, the one that changed last first. GitLab searches in their titles
and descriptions. A page is one request, so nothing is asked for each merge request by itself.

A project's graph is its `branches` and `tags`, and `repository/commits` with `all=true&order=topo`, 100 at a time. GitLab
puts commits in it that are on no branch, such as trial merges, and the viewer leaves those out. **The pages can shift** when
someone pushes, so each one after the first comes with a look at whether the commit before it is still the same. When it
isn't, the page is refused as outdated. The commits of a single branch are asked for by its commit, and those can't shift.

Every request has a time limit, and everything for one answer has 45 seconds, as the viewer waits a
minute. A list is read up to 100 pages and 64 MB, and is too large beyond that. Within the time, what
can pass by itself is tried again: no connection, errors of the server, and rate limits.

## The discussions

They're read with the user, the merge request and the project, whose `permissions` say what the user may
do. A project that's archived, or a locked merge request for those who aren't members, can only be read.
GitLab's own notes are left out.

A place in the provider API is a side and a line number. GitLab's `position` needs both numbers of a line
that didn't change, and a code of them for several lines, so `positions.rs` finds them in the file's diff
in the version the comment was written on.

**A comment is never written twice.** A call that writes is tried again only when GitLab surely didn't
carry it out: it couldn't be reached, or it refused it for its rate limit. When the answer is late, lost
or an error of the server, the viewer is told that it isn't known (`unsure`), and looks. So it is for a
request that comes twice with the same `key` (`keys.rs`), and one without a `key` is refused. After a clear
refusal by GitLab the `key` can be used again. A write isn't begun when there's hardly time left for its
answer.

## Merging and rebasing

Whether a merge request can be merged is GitLab's `detailed_merge_status`. One that isn't known here counts as a
reason not to merge, with a sentence that says to look in GitLab. The user's own right is in `user.can_merge`.

**Only what the user saw is merged.** The version they saw has to be the merge request's, and its last commit
goes along as `sha`, so that GitLab refuses it after a push in between. When it refuses, the merge request
is read again to say why, as GitLab only answers with a status.

A merge or a rebase is never tried again by itself once GitLab may have begun it. The viewer is told that it isn't
known (`unsure`), and looks. GitLab rebases after its answer, and `merge_error` is how it says that it didn't work.

## Where a token goes

- **Only to the address it was connected for.** It's sealed for its user, its server and that address
  (`store.rs`, `crypto.rs`). Changing a server's address disconnects its accounts.
- Redirects are followed only within the API of the same address, where a renamed project's leads.
- Addresses are `https://`. With `ALLOW_HTTP=1`, for development, those of this machine and of private
  networks can be `http://`.
- It's in no answer and in no log. What a server says in an error isn't passed on, as it could repeat it.
- Only people are answered, not a package that calls for a user.

The tokens are in `gitlab.db` and their key is in `tokens.key`, both in the package's data. Without the key
the package doesn't start, rather than lose them.

## Trying it

`docker-compose.yml` runs it in development and tunnels it into a running system as
`dev_review-gitlab`; its header says how. It's only ever tested against [`mock-gitlab`](../mock-gitlab/README.md),
also in its own tests: its address from there is `http://mock-gitlab:8929`, and the tokens are in its README.
