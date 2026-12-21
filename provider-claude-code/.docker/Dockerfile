# syntax=docker/dockerfile:1

# The Rust toolchain, pinned: a new rustc invalidates the whole cached target dir (a cold build of
# every crate), so it changes only when bumped here, in every release Dockerfile at once.
ARG RUST_VERSION=1.100

# Release image: static musl binary + prebuilt frontend + the Claude Code CLI on a minimal Alpine
# base. This is the image in the .brx package (scripts/build-brx.sh).
#
# Multi-platform without emulation: every stage that runs commands runs on the build platform, the
# backend is cross-compiled, and the target-platform stage only copies files in.

# Build context is the repo root: the frontend is a pnpm workspace member that uses ui-kit/.
# The output is the same for every platform, so it's built once.
FROM --platform=$BUILDPLATFORM node:24-alpine AS frontend
ARG PNPM_VERSION=10.30.3
RUN npm install -g pnpm@${PNPM_VERSION}
WORKDIR /src
# Fetch from the lockfile alone, so the download layer survives source changes.
COPY package.json pnpm-lock.yaml pnpm-workspace.yaml ./
RUN --mount=type=cache,target=/pnpm-store pnpm fetch --store-dir /pnpm-store
COPY ui-kit/ ui-kit/
COPY client/ client/
COPY provider-claude-code/frontend/ provider-claude-code/frontend/
RUN --mount=type=cache,target=/pnpm-store \
    pnpm install --offline --frozen-lockfile --store-dir /pnpm-store --filter brxsys-provider-claude-code-frontend... \
 && pnpm --filter brxsys-provider-claude-code-frontend build

FROM --platform=$BUILDPLATFORM rust:${RUST_VERSION}-alpine AS backend
ARG TARGETARCH
RUN apk add --no-cache musl-dev zig cargo-zigbuild
RUN case "${TARGETARCH}" in \
        amd64) arch=x86_64 ;; \
        arm64) arch=aarch64 ;; \
        *) echo "unsupported platform: ${TARGETARCH}" >&2; exit 1 ;; \
    esac \
 && echo "${arch}-unknown-linux-musl" > /rust-target \
 && rustup target add "$(cat /rust-target)"
# The backend implements the agent's provider API, a crate it uses by path from the agent's folder,
# so both keep their places in the repo.
COPY agent/provider-api/ /src/agent/provider-api/
COPY provider-claude-code/backend/ /src/provider-claude-code/backend/
WORKDIR /src/provider-claude-code/backend
# The caches are per arch, as both platforms may build at once. Cargo's own lock is outside the
# registry mount, so it's locked here, or parallel builds race unpacking the same crates.
RUN --mount=type=cache,id=cargo-registry-${TARGETARCH},target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,id=provider-claude-code-target-${TARGETARCH},target=/src/provider-claude-code/backend/target \
    --mount=type=cache,id=zig-${TARGETARCH},target=/root/.cache \
    cargo zigbuild --release --locked --target "$(cat /rust-target)" \
 && cp "target/$(cat /rust-target)/release/brxsys-provider-claude-code" /brxsys-provider-claude-code

# The Claude Code CLI is a native binary, published per platform as its own npm package; the musl
# build needs nothing but musl, so no Node in the image. Pinned: the provider drives its flags and
# stream-json output, so a new version is a deliberate upgrade.
FROM --platform=$BUILDPLATFORM node:24-alpine AS claude
ARG TARGETARCH
ARG CLAUDE_CODE_VERSION=2.1.354
WORKDIR /tmp/claude
RUN case "${TARGETARCH}" in \
        amd64) arch=x64 ;; \
        arm64) arch=arm64 ;; \
        *) echo "unsupported platform: ${TARGETARCH}" >&2; exit 1 ;; \
    esac \
 && npm pack --silent "@anthropic-ai/claude-code-linux-${arch}-musl@${CLAUDE_CODE_VERSION}" \
 && tar -xzf ./*.tgz \
 && install -m 755 package/claude /claude

# The runtime's additions to the base image, prepared as files to copy in: the app user and its
# /data (the system mounts over it; it's for running the image elsewhere).
FROM --platform=$BUILDPLATFORM alpine:3 AS runtime
RUN addgroup -g 1000 app \
 && adduser -D -H -u 1000 -G app app \
 && mkdir -p /out/etc /out/data \
 && cp /etc/passwd /etc/group /out/etc/ \
 && chown app:app /out/data

FROM alpine:3
COPY --from=runtime /out/ /
COPY --from=claude /claude /usr/local/bin/claude
COPY --from=backend /brxsys-provider-claude-code /usr/local/bin/brxsys-provider-claude-code
COPY --from=frontend /src/provider-claude-code/frontend/dist /srv/www
# Claude Code keeps its config and sessions in the data dir, and doesn't update itself.
ENV LISTEN_ADDR=0.0.0.0:8080 \
    STATIC_DIR=/srv/www \
    CLAUDE_CONFIG_DIR=/data/claude \
    DISABLE_AUTOUPDATER=1
# The uid the system's data dirs belong to (its default).
USER app
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/brxsys-provider-claude-code"]
