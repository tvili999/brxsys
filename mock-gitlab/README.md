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
curl http://localhost:8929/api/v4/version
```

| Variable | Default | |
|---|---|---|
| `EXTERNAL_URL` | `http://localhost:8929` | The address in the links it answers with. With a path (`http://localhost:8929/gitlab`), everything is under that path, as in a GitLab that shares its host. |
| `LISTEN_ADDR` | `0.0.0.0:8929` | |

## The API

Under `/api/v4`, by [GitLab's documentation](https://docs.gitlab.com/api/rest/). Only what's here
exists, and the rest is a 404.

| Endpoint | |
|---|---|
| `GET /version` | |
