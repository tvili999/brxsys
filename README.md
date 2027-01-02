# brxsys

A self-hosted system for running apps and AI agents on your own machine. One Rust service, the
**system**, owns users, auth and a web shell, and runs every app as a Docker container: a
**package**. Packages are found by each other through labels in their manifests, and that's how the
pieces here plug together: the agent finds model providers, tools and skills; the environment core
finds environment providers; every page finds the file viewer.

```
browser ──▶ system (:8080)  shell UI, login, tokens, file store, notifications
              │  /pkg/<name>/…  reverse proxy (HTTP, SSE, WebSocket)
              ├──▶ agent ──▶ provider-claude-code,      (label brxsys.ai-provider)
              │      │       provider-anthropic, provider-ollama
              │      ├────▶ environment                 (label brxsys.ai-tools)
              │      ├────▶ kanban, scripts, vault      (label brxsys.ai-skills)
              │      ├────▶ ui-maker, vault             (label brxsys.ai-ui)
              │      ├────▶ provider-stt                (label brxsys.stt-provider)
              │      └────▶ provider-tts                (label brxsys.tts-provider)
              ├──▶ environment ──▶ environment-incus,   (label brxsys.environment-provider)
              │                    environment-remote
              ├──▶ file-viewer                          (label brxsys.file-viewer)
              ├──▶ provider-embeddings                  (label brxsys.embedding-provider)
              ├──▶ repos ──▶ review-gitlab,             (label brxsys.review-provider)
              │              review-test
              └──▶ dev tunnels (dev-client), served like installed packages
```

## What's in the repo

### The platform

| Directory | What it is |
|---|---|
| `system/` | The core. Rust (axum, SQLite) backend and React shell. Users and login, API tokens, package tokens, installs `.brx` packages and runs them through the host's Docker, proxies `/pkg/<name>/…` to them, snapshots, a file store, Web Push notifications, and dev tunnels. `system/host/` has `brx-autoupdate`, a systemd timer that keeps a host on the newest image with rollback. |
| `ui-kit/` | `@brxsys/ui-kit`: the shared look (tokens, CSS classes, React components) for the shell and every package. See its [README](ui-kit/README.md). |
| `client/` | `@brxsys/client`: browser helpers for package pages: the user's token, embedding other packages, shell modals, `previewFiles`, listening to the microphone. See its [README](client/README.md). |
| `dev-client/` | Tunnels an app under development into a running system, served at `/pkg/<name>/` as if installed. See its [README](dev-client/README.md). |
| `demo-app/` | The smallest package, the one to copy when starting a new one. See its [README](demo-app/README.md). |
| `mock-gitlab/` | A stand-in for GitLab's merge request API, for development and tests. Not a package. See its [README](mock-gitlab/README.md). |

### Packages

| Package | What it does |
|---|---|
| `agent/` | The AI agent: chat sessions, subagents (which may start from the session's whole conversation), tool approvals, queued messages, skills, automations. Talks to models through provider packages (`agent/provider-api`), directly or through model routes (another model when one's usage limit is reached, if the user chooses) and auto models (a route for planning and one for implementing, picked per request), and gets tools and skills from other packages (`agent/tool-api`). Its `brx_request` tool calls other packages' APIs as the session's user. |
| `provider-claude-code/` | A model provider for the agent, backed by Claude Code. |
| `provider-anthropic/` | A model provider for the agent, backed by the Anthropic API with an API key (billed per token). |
| `provider-ollama/` | A model provider for the agent, backed by the models on an Ollama server of yours, whose address is set in the package's settings. |
| `provider-embeddings/` | Embedding models for search by meaning, run on this machine's CPU: download and remove them in the package's settings, and other packages turn texts into vectors with them (`provider-embeddings/provider-api`). |
| `provider-stt/` | Speech to text on this machine's CPU, for the agent's voice panel: download and remove the model and try it with the microphone in the package's settings, and choose it in the agent's under "Speech to text". With a second model it can listen to one person only, while others talk or a film is on. The audio is neither kept nor logged. Other packages can have speech turned into text with it too (`provider-stt/provider-api`). |
| `provider-tts/` | Text to speech on this machine's CPU, with [Piper](https://github.com/OHF-Voice/piper1-gpl) voices in Hungarian and English, for the spoken answers of the agent's voice panel: download, try and remove them in the package's settings, and choose them in the agent's under "Spoken answers". Other packages have sentences spoken with them (`provider-tts/provider-api`). Neither the texts nor the speech are kept or logged. |
| `environment/` | The environment core: lists every provider's environments (VMs, containers, remote machines) on one page and gives the agent the `environment_*` tools (shell, read/write files). Keeps no state. The provider API is in [`environment/provider-api`](environment/provider-api/README.md). |
| `environment-incus/` | Environment provider: Incus VMs (runs privileged). |
| `environment-remote/` | Environment provider: existing machines over SSH. |
| `kanban/` | Shared boards of folders, columns and tasks. A column can have a pipeline that runs agent sessions or scripts when a task enters it. |
| `wiki/` | One shared tree of Markdown pages, nested as deep as you like. Every change is kept as a version that names who made it, and the agent session if it was one. Search finds pages by their words, and by meaning with a model of an embedding provider. See its [README](wiki/README.md). |
| `repos/` | Each user's favorite projects from all their git hosts, a project's merge requests with their tasks, and a merge request's changed files and their changes, in a tab of the kanban's tasks or on its own page. The merge requests come from provider packages ([`repos/provider-api`](repos/provider-api/README.md)). See its [README](repos/README.md). |
| `review-gitlab/` | Merge requests and projects from GitLab servers for `repos`, each user with their own token. See its [README](review-gitlab/README.md). |
| `review-test/` | A review provider with sample data, to try `repos` with and to copy when writing one. See its [README](review-test/README.md). |
| `ui-maker/` | UIs made to order in the agent's chat: the agent describes one and gives its data, a model writes it, and it runs in a sandboxed frame in the reply. See its [README](ui-maker/README.md). |
| `scripts/` | Scripts in `/shared/scripts/<name>/` (a `script.yml` and its files), each run in a fresh container, on demand or on a cron schedule. |
| `vault/` | Credentials (logins, tokens, API keys, SSH keys), encrypted, readable by the agent and VMs without putting them in the chat. |
| `file-viewer/` | Previews files for the other packages: images, video/audio (streamed), PDFs, text. See its [README](file-viewer/README.md). |

## Packages

A package is a `.brx` file: a zip with `manifest.json`, the icon, and `image.tar`, a Docker image in
`docker save` format.

```json
{
  "name": "kanban",
  "version": "0.1.0",
  "icon": "icon.svg",
  "port": 8080,
  "permissions": [],
  "labels": { "brxsys.ai-skills": "1", "brxsys.task-lookup": "1" }
}
```

- `port` is the HTTP port the container listens on. The system serves it at `/pkg/<name>/`, with
  the prefix stripped, and passes the user in `X-Brxsys-User`, `X-Brxsys-Username` and
  `X-Brxsys-Source-Pkg`.
- Each package gets its own data dir (at `data_dir`, `/data` by default) and a dir shared by all
  packages at `/shared`. Removing a package keeps its data, so reinstalling picks it up again.
- `permissions` are `docker_host_access` (the host's Docker socket) and `privileged`. Both
  effectively hand over the host, and each needs an explicit grant at install.
- `labels` mean nothing to the system; packages find each other with
  `GET /api/packages?label=<key>=<value>`.
- Packages register their own pages with the system: `page`s are listed in the shell and can be
  pinned, `settings` pages show up under the package in the system's settings.

Install a package from the shell's settings, or with `POST /api/packages` (multipart: a `file`
field with the `.brx` and a `grant` field per requested permission). Snapshots save a package's
image and data together, so a bad upgrade can be undone.

Build a `.brx` from a project:

```sh
scripts/build-brx.sh agent                 # for the Docker host's platform
scripts/build-brx.sh agent linux/arm64     # → agent/dist/agent-0.1.0-arm64.brx
```

`scripts/fetch-brx.sh <project> <tag>` makes one from an image CI already pushed instead.
Both need `docker buildx`, `jq` and `bsdtar`.

## Running it

Needs Docker with compose. The system and the dev clients share an external network:

```sh
docker network create brxsys     # once
```

**Release build:**

```sh
cd system
ADMIN_PASSWORD=change-me docker compose -f docker-compose.release.yml up -d --build
```

Open http://localhost:8080 and sign in as `admin` (`ADMIN_USERNAME` changes it). Data (the SQLite
database, files, package data, snapshots) goes to `system/data/`. The system mounts
`/var/run/docker.sock` to run the packages.

**Development**, with backend and frontend hot reload (the admin password defaults to `admin`):

```sh
cd system && docker compose up -d
```

| Variable | Default | |
|---|---|---|
| `ADMIN_USERNAME` | `admin` | Seeded admin user. |
| `ADMIN_PASSWORD` | `admin` in dev, required in release | Its password. |
| `PASSWORD_LOGIN` | `on` | `off` leaves only the [identity provider](#turning-password-login-off) to log in with. |
| `LISTEN_ADDR` | `0.0.0.0:8080` | |
| `DATA_DIR` | `/data` | |
| `DATABASE_PATH` | `$DATA_DIR/db.sqlite` | |
| `SNAPSHOT_LIMIT` | `5` | Snapshots kept per package. |
| `HOST_DATA_DIR` | detected | The data dir's path on the host, for package bind mounts. |

### Logging in with an identity provider

People can log in with their account at an OpenID Connect provider, such as Authentik, Keycloak or
Authelia, next to the password login. Set it up on the server. Without these variables nothing changes,
and with only some of them the system doesn't start and says which one is missing:

| Variable | |
|---|---|
| `OIDC_ISSUER` | The provider's issuer, exactly as it writes it, such as `https://auth.example.com/application/o/brxsys/`. |
| `OIDC_CLIENT_ID` | The id of the system's application at the provider. |
| `OIDC_CLIENT_SECRET` | Its secret. |
| `OIDC_NAME` | The provider's name, for the button on the login page. |
| `OIDC_GROUP` | Optional: the group whose members can log in. Without it, only connected accounts can. |

1. At the provider, make an application with a client secret, and with
   `https://<your system>/login/callback` as its return address (redirect URI). Limit it to the same group.
   The provider has to send the groups as `groups` in the ID token.
2. Set the variables and restart the system.
3. Sign in with the admin's password, and connect the admin's account in **Settings > Account**. Until
   then, accounts that the system doesn't know are refused.

Members of the group then get a user of their own at their first login. **Every user can do everything in
the system**, so the group should only have people you trust with it. The group is checked at every login:
someone who left it can't log in again, but a login lasts up to 7 days, and API tokens stay valid until
they're revoked.

#### Turning password login off

With `PASSWORD_LOGIN=off`, people log in only through the provider, so its second factor can't be gone
around with a password. It needs the `OIDC_…` variables above, and takes effect **once the admin's account
is connected** (the user in `ADMIN_USERNAME`), without another restart. Until then the password still
works, and the log and **Settings > Account** say so.

The login page then shows only the provider's button, `POST /api/auth/login` answers 403, and connected
accounts can't be disconnected. Whoever is logged in stays logged in, and API tokens keep working.

**To get back in when the provider is down**, remove `PASSWORD_LOGIN` on the server or set it to `on`, and
restart the system. The admin can then sign in with `ADMIN_PASSWORD`.

### A mock identity provider

`system/backend/examples/mock-idp` is a small OpenID Connect provider that behaves like Authentik, to
develop and test logging in without a real one. It's never part of the release image. Start it next to
the system in development:

```sh
cd system && docker compose --profile mock-idp up -d mock-idp
```

Its page, http://mock-idp.localhost:8930, shows the people who can log in and the requests that arrived,
and switches failures on and off. **Reset** forgets the requests and turns the failures off. That address
leads to it from the browser and from the system's container alike.

The settings that go with it, for the system, for example in `system/.env`:

| Variable | Value |
|---|---|
| `OIDC_ISSUER` | `http://mock-idp.localhost:8930/application/o/brxsys/` |
| `OIDC_CLIENT_ID` | `brxsys` |
| `OIDC_CLIENT_SECRET` | `mock-secret` |
| `OIDC_NAME` | `Mock` |
| `OIDC_GROUP` | `brx` |

It only returns to `http://localhost:8080/login/callback`. When the system is opened at another address,
give that one in `MOCK_IDP_RETURN_ADDRESSES`, with commas between several.

With a Rust toolchain, `cargo run --example mock-idp` in `system/backend` does the same without Docker, at
http://localhost:8930. The variables are then `LISTEN_ADDR`, `EXTERNAL_URL` and `RETURN_ADDRESSES`.

Failures can be switched from a script too, by the names in `/mock/state`:

```sh
curl -X PUT http://mock-idp.localhost:8930/mock/failures/wrong_nonce
curl -X DELETE http://mock-idp.localhost:8930/mock/failures/wrong_nonce
curl -X POST http://mock-idp.localhost:8930/mock/reset
```

`no_answer`, `late_answer` and `server_error` are for the endpoints that the system calls, not for the
login page. So they can be switched on while someone is choosing who logs in, and the login then fails
after it.

### Self-hosting notes

- **Data ownership.** Package containers run as uid 1000 and keep their data under the system's
  data dir. Build the system image with `UID=1000` (the default) and keep `./data` owned by uid
  1000, even when another host user runs the stack, or packages can't open their SQLite files.
- **No registry needed.** The release compose builds the system image locally, and
  `scripts/build-brx.sh` builds packages locally. Only `system/host/brx-autoupdate` and
  `scripts/fetch-brx.sh` expect a registry (CI-pushed images).
- **First build is slow.** Rust release builds with LTO: expect tens of minutes for the system on
  a laptop CPU, a few minutes per package. A persistent buildx builder keeps the caches.
- **Port.** The compose files publish `8080`; change the mapping (e.g. `127.0.0.1:8090:8080`)
  and put a TLS proxy in front if it's reachable beyond localhost.
- Upgrading the system restarts its packages, and with them any VMs they run.

## Developing a package

Every package has a `docker-compose.yml` that runs it with hot reload next to a dev client, which
tunnels it into the running system as `dev_<name>`:

```sh
# system settings → API tokens → create one
echo BRXSYS_API_TOKEN=bxu_... > kanban/.env
cd kanban && docker compose up -d --build
# → http://localhost:8080/pkg/dev_kanban/
```

The compose file's header says where to open it and any extras (e.g. tunnelling into a remote
system too). Start a new package by copying `demo-app/`, and add its frontend to
`pnpm-workspace.yaml` so it can use the ui-kit and client.

Layout of a package:

```
<package>/
  manifest.json, icon.svg
  backend/            Rust (axum); registers pages, serves the built frontend
  frontend/           React + Vite, on @brxsys/ui-kit and @brxsys/client
  .docker/            Dockerfile (release, repo root as context) and Dockerfile.dev
  docker-compose.yml  dev: hot reload + dev client
```

Checks: `cargo test` and `cargo clippy --all-targets` in `backend/`; `npx tsc -b`, `pnpm -s lint`
(oxlint) and `pnpm -s test` (vitest) in `frontend/`. The UI kit's gallery runs with
`pnpm --filter @brxsys/ui-kit dev`.

## Extension points

| Label | API | Implemented by |
|---|---|---|
| `brxsys.ai-provider` | Models for the agent and `ui-maker`: `GET` models, `POST` messages as SSE. See `agent/provider-api`. | `provider-claude-code`, `provider-anthropic`, `provider-ollama` |
| `brxsys.ai-tools` | Tools for the agent, seen as `<package>_<tool>`. See `agent/tool-api`. | `environment`, `wiki` |
| `brxsys.ai-skills` | Skills (`SKILL.md`) for the agent, seen as `<package>/<skill>`. See `agent/tool-api`. | `agent`, `kanban`, `scripts`, `ui-maker`, `vault`, `wiki` |
| `brxsys.ai-ui` | UIs the agent shows in its replies: a page inline or as a block, which can take an answer. See `agent/tool-api`, and [`client`](client/README.md#uis-in-the-agents-chat) for the page. | `demo-app`, `ui-maker`, `vault` |
| `brxsys.task-view` | Pages shown as tabs of the kanban's tasks, on those that have the metadata they need. See [`kanban/task-view-api`](kanban/task-view-api/README.md). | `demo-app`, `repos` |
| `brxsys.task-lookup` | Finding the kanban's tasks by a value in their metadata, asked as the signed-in user. See [`kanban/task-lookup-api`](kanban/task-lookup-api/README.md). | `kanban` |
| `brxsys.review-provider` | Merge requests and projects for `repos`, asked by its page as the signed-in user. See [`repos/provider-api`](repos/provider-api/README.md). | `review-gitlab`, `review-test` |
| `brxsys.environment-provider` | Environments for the environment core. See [`environment/provider-api`](environment/provider-api/README.md). | `environment-incus`, `environment-remote` |
| `brxsys.embedding-provider` | Embedding models for other packages: `GET` models, `POST` texts to get their vectors. See `provider-embeddings/provider-api`. | `provider-embeddings` |
| `brxsys.stt-provider` | Speech to text for other packages: `GET` models, and a WebSocket that takes the audio as it's spoken and answers with its phrases, of one voice only if it's given a sample. See `provider-stt/provider-api`. | `provider-stt` |
| `brxsys.tts-provider` | Text to speech for other packages: `GET` voices, `POST` a sentence to get it as a WAV. See `provider-tts/provider-api`. | `provider-tts` |
| `brxsys.file-viewer` | A `/view` page that previews files in a shell modal. See [`client`](client/README.md#previewing-files). | `file-viewer` |

## License

[AGPL-3.0-only](LICENSE). `provider-tts/backend/src/piper.rs` is ported from Piper, which is
GPL-3.0-or-later ([its text](provider-tts/LICENSE.piper)), and that package's image has espeak-ng,
under the same license.
