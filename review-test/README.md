# Review test

A review provider with sample data: made-up merge requests at `https://git.example.com/`, to try the
`repos` package with, and to copy when writing a provider. The contract is in
[`repos/provider-api`](../repos/provider-api/README.md).

Its page lists the addresses of the samples, with what each is there to show: a usual merge request,
every kind of file, 300 files with 20,000 changed lines, 120 commits that have to be rebased before they can be merged, one without changes, one that
gets a new version with another last commit every minute, one that answers slowly, one whose host
can't be reached, and one that needs a connected account. Connecting is a button, and the same page
disconnects again. Any other number is a merge request that isn't there, and stopping the package is
a provider that can't be reached.

Merging and rebasing them is kept in memory for each user, and the page has a button that undoes it.

It has a few projects too: one with the merge requests above, one without a group and with a name
that's easy to show wrong, one that answers slowly, and one that was renamed. An address that isn't one of
theirs is a project that isn't there. The merge requests are listed five at a time, to see how more are loaded.

The project with the merge requests has a graph, 15 commits at a time: a branch that starts from another one, branches that
are merged into one another, a merge of three, a second root, tags, and a commit that's on no branch and must not be
drawn. The other projects have an empty repository.

`docker-compose.yml` tunnels it into a running system as `dev_review-test`. `scripts/build-brx.sh
review-test` builds the package.

It has no discussions: `review-gitlab` is the provider to look at for those.
