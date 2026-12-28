# Mock GitLab

A stand-in for GitLab, for developing and testing what talks to its merge request API. Nothing in
this repo is ever tested against a real GitLab. It's not a package and isn't installed anywhere. All
its data is made up and in memory: a restart brings back the sample data.

## Running it

```sh
cd mock-gitlab && docker compose up -d --build
```

It needs the `brxsys` network of the other dev setups (`docker network create brxsys`, once). From
this machine it's at http://localhost:8929, and from the containers on that network at
`http://mock-gitlab:8929`. With a Rust toolchain, `cargo run` does the same without Docker.

```sh
curl -H 'PRIVATE-TOKEN: mock-anna' http://localhost:8929/api/v4/user
```

| Variable | Default | |
|---|---|---|
| `EXTERNAL_URL` | `http://localhost:8929` | The address in the links it answers with. With a path (`http://localhost:8929/gitlab`), everything is under that path, as in a GitLab that shares its host. |
| `LISTEN_ADDR` | `0.0.0.0:8929` | |

## Users and tokens

| Token | User | |
|---|---|---|
| `mock-anna` | anna | `api`: reads and comments |
| `mock-anna-read` | anna | `read_api`: can't comment |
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
| `example/platform/web/shop` (101) | anna (maintainer), ben (developer) | `!1` has every kind of change, in two versions. `!2` is empty. `!3` is very large: 320 files, one `too_large` and the last ones `collapsed`, with 130 discussions. `!4` is merged. |
| `example/platform/api` (102) | ben | `!1` is a draft |
| `example/handbook` (103) | Everyone, also without a token | `!1` has texts that are easy to show wrong |

## The API

Under `/api/v4`, by [GitLab's documentation](https://docs.gitlab.com/api/rest/). Only what's here
exists, and the rest is a 404.

| Endpoint | |
|---|---|
| `GET /version`, `GET /user` | |
| `GET /personal_access_tokens/self` | The token of the request: its scopes and when it expires |
| `GET /projects/:id/merge_requests/:iid` | |
| `GET …/versions`, `GET …/versions/:version_id` | With `unidiff` |
| `GET …/diffs` | In pages, with `unidiff` |
| `GET …/discussions`, `GET …/discussions/:id` | In pages |
| `POST …/discussions` | On the merge request |
| `POST …/discussions/:id/notes` | A reply |
| `PUT …/discussions/:id` | `resolved`, by a developer or who opened the merge request |
| `PUT …/discussions/:id/notes/:note_id` | `body` of one's own note, or `resolved` |
| `DELETE …/discussions/:id/notes/:note_id` | One's own note. Maintainers can change everyone's. |

Parameters can be JSON, a form (also multipart) or in the address.
