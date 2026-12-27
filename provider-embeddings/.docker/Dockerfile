# syntax=docker/dockerfile:1

# The Rust toolchain, pinned: a new rustc invalidates the whole cached target dir (a cold build of
# every crate), so it changes only when bumped here, in every release Dockerfile at once.
ARG RUST_VERSION=1.100

# Release image: the backend, ONNX Runtime and the prebuilt frontend on a slim Debian, since ONNX
# Runtime's own builds need glibc and libstdc++. This is the image in the .brx package
# (scripts/build-brx.sh).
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
COPY provider-embeddings/frontend/ provider-embeddings/frontend/
RUN --mount=type=cache,target=/pnpm-store \
    pnpm install --offline --frozen-lockfile --store-dir /pnpm-store --filter brxsys-provider-embeddings-frontend... \
 && pnpm --filter brxsys-provider-embeddings-frontend build

FROM --platform=$BUILDPLATFORM rust:${RUST_VERSION}-alpine AS backend
ARG TARGETARCH
RUN apk add --no-cache musl-dev zig cargo-zigbuild
# With the oldest glibc that ONNX Runtime needs too.
RUN case "${TARGETARCH}" in \
        amd64) arch=x86_64 ;; \
        arm64) arch=aarch64 ;; \
        *) echo "unsupported platform: ${TARGETARCH}" >&2; exit 1 ;; \
    esac \
 && echo "${arch}-unknown-linux-gnu" > /rust-target \
 && rustup target add "$(cat /rust-target)"
# The backend uses the API crate by path, so both keep their places in the repo.
COPY provider-embeddings/provider-api/ /src/provider-embeddings/provider-api/
COPY provider-embeddings/backend/ /src/provider-embeddings/backend/
WORKDIR /src/provider-embeddings/backend
# The caches are per arch, as both platforms may build at once. Cargo's own lock is outside the
# registry mount, so it's locked here, or parallel builds race unpacking the same crates.
RUN --mount=type=cache,id=cargo-registry-${TARGETARCH},target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,id=provider-embeddings-target-${TARGETARCH},target=/src/provider-embeddings/backend/target \
    --mount=type=cache,id=zig-${TARGETARCH},target=/root/.cache \
    cargo zigbuild --release --locked --target "$(cat /rust-target).2.28" \
 && cp "target/$(cat /rust-target)/release/brxsys-provider-embeddings" /brxsys-provider-embeddings

# ONNX Runtime, which runs the models: Microsoft's build, one shared library.
FROM --platform=$BUILDPLATFORM alpine:3 AS onnxruntime
ARG TARGETARCH
ARG ONNXRUNTIME_VERSION=1.31.1
WORKDIR /tmp/ort
RUN case "${TARGETARCH}" in \
        amd64) arch=x64 sha256=c849e36a1ef3e22d4ff217b9d1ce4a3cf5b9467b975610913ae959ad5b16bdc9 ;; \
        arm64) arch=aarch64 sha256=5317505e2da99be65f8e2775ba3c2afd6d2961fd78aba1bd8f56159f48820c78 ;; \
        *) echo "unsupported platform: ${TARGETARCH}" >&2; exit 1 ;; \
    esac \
 && wget -qO ort.tgz "https://github.com/microsoft/onnxruntime/releases/download/v${ONNXRUNTIME_VERSION}/onnxruntime-linux-${arch}-${ONNXRUNTIME_VERSION}.tgz" \
 && echo "${sha256}  ort.tgz" | sha256sum -c - \
 && tar -xzf ort.tgz --strip-components=1 \
 && install -m 755 "lib/libonnxruntime.so.${ONNXRUNTIME_VERSION}" /libonnxruntime.so \
 && install -m 644 LICENSE ThirdPartyNotices.txt /

# The runtime's additions to the base image, prepared as files to copy in: the CA certificates the
# downloads' TLS trusts, the app user and its /data (the system mounts over it; it's for running
# the image elsewhere).
FROM --platform=$BUILDPLATFORM debian:trixie-slim AS runtime
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates \
 && groupadd -g 1000 app \
 && useradd -M -u 1000 -g app app \
 && mkdir -p /out/etc/ssl/certs /out/data \
 && cp /etc/passwd /etc/group /out/etc/ \
 && cp /etc/ssl/certs/ca-certificates.crt /out/etc/ssl/certs/ \
 && chown app:app /out/data

FROM debian:trixie-slim
COPY --from=runtime /out/ /
COPY --from=onnxruntime /libonnxruntime.so /usr/local/lib/libonnxruntime.so
COPY --from=onnxruntime /LICENSE /ThirdPartyNotices.txt /usr/local/share/doc/onnxruntime/
COPY --from=backend /brxsys-provider-embeddings /usr/local/bin/brxsys-provider-embeddings
COPY --from=frontend /src/provider-embeddings/frontend/dist /srv/www
ENV LISTEN_ADDR=0.0.0.0:8080 \
    STATIC_DIR=/srv/www \
    ORT_DYLIB_PATH=/usr/local/lib/libonnxruntime.so
# The uid the system's data dirs belong to (its default).
USER app
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/brxsys-provider-embeddings"]
