# syntax=docker/dockerfile:1

# The Rust toolchain, pinned: a new rustc invalidates the whole cached target dir (a cold build of
# every crate), so it changes only when bumped here, in every release Dockerfile at once.
ARG RUST_VERSION=1.100

# Release image: static musl binary + prebuilt frontend on a minimal Alpine base. This is the image
# in the .brx package (scripts/build-brx.sh).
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
COPY agent/frontend/ agent/frontend/
RUN --mount=type=cache,target=/pnpm-store \
    pnpm install --offline --frozen-lockfile --store-dir /pnpm-store --filter brxsys-agent-frontend... \
 && pnpm --filter brxsys-agent-frontend build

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
# The backend uses the provider-api and tool-api crates next to it, and the speech-to-text and
# text-to-speech providers', by path, so they keep their places.
COPY agent/provider-api/ /src/agent/provider-api/
COPY agent/tool-api/ /src/agent/tool-api/
COPY provider-stt/provider-api/ /src/provider-stt/provider-api/
COPY provider-tts/provider-api/ /src/provider-tts/provider-api/
COPY agent/backend/ /src/agent/backend/
WORKDIR /src/agent/backend
# The caches are per arch, as both platforms may build at once. Cargo's own lock is outside the
# registry mount, so it's locked here, or parallel builds race unpacking the same crates.
RUN --mount=type=cache,id=cargo-registry-${TARGETARCH},target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,id=agent-target-${TARGETARCH},target=/src/agent/backend/target \
    --mount=type=cache,id=zig-${TARGETARCH},target=/root/.cache \
    cargo zigbuild --release --locked --target "$(cat /rust-target)" \
 && cp "target/$(cat /rust-target)/release/brxsys-agent" /brxsys-agent

# The runtime's additions to the base image, prepared as files to copy in: the app user, its /data
# and /shared (the system mounts over them; they're for running the image elsewhere), and
# setpriv. setpriv (busybox's lacks --reuid) is installed into a separate root for the target's
# arch, without running its scripts, and only its binary and libraries are taken.
FROM --platform=$BUILDPLATFORM alpine:3 AS runtime
ARG TARGETARCH
RUN case "${TARGETARCH}" in \
        amd64) arch=x86_64 ;; \
        arm64) arch=aarch64 ;; \
        *) echo "unsupported platform: ${TARGETARCH}" >&2; exit 1 ;; \
    esac \
 && apk add --no-cache --no-scripts --initdb --root /target --arch "${arch}" \
        --keys-dir "/usr/share/apk/keys/${arch}" --repositories-file /etc/apk/repositories setpriv \
 && addgroup -g 1000 app \
 && adduser -D -H -u 1000 -G app app \
 && mkdir -p /out/etc /out/usr/lib /out/usr/local/bin /out/data /out/shared \
 && cp /etc/passwd /etc/group /out/etc/ \
 && chown app:app /out/data /out/shared \
 && cp /target/bin/setpriv /out/usr/local/bin/ \
 && cp -P /target/usr/lib/libcap-ng.so* /target/usr/lib/libeconf.so* /out/usr/lib/

FROM alpine:3
COPY --from=runtime /out/ /
COPY --from=backend /brxsys-agent /usr/local/bin/brxsys-agent
COPY --chmod=755 agent/.docker/entrypoint.sh /usr/local/bin/entrypoint.sh
COPY --from=frontend /src/agent/frontend/dist /srv/www
ENV LISTEN_ADDR=0.0.0.0:8080 \
    STATIC_DIR=/srv/www
# No USER: the entrypoint starts as root to join the Docker socket's group, then drops to app.
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/entrypoint.sh"]
