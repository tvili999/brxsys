# syntax=docker/dockerfile:1

# The Rust toolchain, pinned: a new rustc invalidates the whole cached target dir (a cold build of
# every crate), so it changes only when bumped here, in every release Dockerfile at once.
ARG RUST_VERSION=1.100

# Release image: the backend, sherpa-onnx and the prebuilt frontend on a slim Debian, since
# sherpa-onnx's own builds need glibc and libstdc++. This is the image in the .brx package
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
COPY provider-stt/frontend/ provider-stt/frontend/
RUN --mount=type=cache,target=/pnpm-store \
    pnpm install --offline --frozen-lockfile --store-dir /pnpm-store --filter brxsys-provider-stt-frontend... \
 && pnpm --filter brxsys-provider-stt-frontend build

# sherpa-onnx, which runs the models, with its ONNX Runtime: its project's build, as shared libraries.
FROM --platform=$BUILDPLATFORM alpine:3 AS sherpa
ARG TARGETARCH
# The version of the crate in the backend's Cargo.toml.
ARG SHERPA_ONNX_VERSION=2.0.4
WORKDIR /tmp/sherpa
RUN case "${TARGETARCH}" in \
        amd64) build=linux-x64-shared-lib sha256=aa6c181dc00285bb56ad0c9d7dcce77e536d44e265f96cb87da29cc8761ab242 ;; \
        arm64) build=linux-aarch64-shared-cpu-lib sha256=1d2aa0aa974438cca101bb7cbf54995bf305ac0f6992d058f2b3fe29b5c2008c ;; \
        *) echo "unsupported platform: ${TARGETARCH}" >&2; exit 1 ;; \
    esac \
 && wget -qO sherpa.tar.bz2 "https://github.com/k2-fsa/sherpa-onnx/releases/download/v${SHERPA_ONNX_VERSION}/sherpa-onnx-v${SHERPA_ONNX_VERSION}-${build}.tar.bz2" \
 && echo "${sha256}  sherpa.tar.bz2" | sha256sum -c - \
 && tar -xjf sherpa.tar.bz2 --strip-components=1 \
 && mkdir /out \
 && install -m 755 lib/libsherpa-onnx-c-api.so lib/libonnxruntime.so /out/
# Their licenses, which the archive doesn't have.
ARG ONNXRUNTIME_VERSION=1.28.2
ADD --chmod=644 --checksum=sha256:cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30 \
    https://raw.githubusercontent.com/k2-fsa/sherpa-onnx/v${SHERPA_ONNX_VERSION}/LICENSE /doc/sherpa-onnx/
ADD --chmod=644 --checksum=sha256:2f07c72751aed99790b8a4869cf2311df85a860b22ded05fa22803587a48922c \
    https://raw.githubusercontent.com/microsoft/onnxruntime/v${ONNXRUNTIME_VERSION}/LICENSE /doc/onnxruntime/
ADD --chmod=644 --checksum=sha256:0e07b95f3a8d6230037707c5c4a2b554d12c4cb67369669ac255635528ffcee2 \
    https://raw.githubusercontent.com/microsoft/onnxruntime/v${ONNXRUNTIME_VERSION}/ThirdPartyNotices.txt /doc/onnxruntime/

FROM --platform=$BUILDPLATFORM rust:${RUST_VERSION}-alpine AS backend
ARG TARGETARCH
RUN apk add --no-cache musl-dev zig cargo-zigbuild
# With an older glibc than the runtime image has.
RUN case "${TARGETARCH}" in \
        amd64) arch=x86_64 ;; \
        arm64) arch=aarch64 ;; \
        *) echo "unsupported platform: ${TARGETARCH}" >&2; exit 1 ;; \
    esac \
 && echo "${arch}-unknown-linux-gnu" > /rust-target \
 && rustup target add "$(cat /rust-target)"
# The backend uses the API crate by path, so both keep their places in the repo.
COPY provider-stt/provider-api/ /src/provider-stt/provider-api/
COPY provider-stt/backend/ /src/provider-stt/backend/
COPY --from=sherpa /out/ /sherpa/
ENV SHERPA_ONNX_LIB_DIR=/sherpa
WORKDIR /src/provider-stt/backend
# The caches are per arch, as both platforms may build at once. Cargo's own lock is outside the
# registry mount, so it's locked here, or parallel builds race unpacking the same crates.
RUN --mount=type=cache,id=cargo-registry-${TARGETARCH},target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,id=provider-stt-target-${TARGETARCH},target=/src/provider-stt/backend/target \
    --mount=type=cache,id=zig-${TARGETARCH},target=/root/.cache \
    cargo zigbuild --release --locked --target "$(cat /rust-target).2.28" \
 && cp "target/$(cat /rust-target)/release/brxsys-provider-stt" /brxsys-provider-stt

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
COPY --from=sherpa /out/ /usr/local/lib/
COPY --from=sherpa /doc/ /usr/local/share/doc/
COPY --from=backend /brxsys-provider-stt /usr/local/bin/brxsys-provider-stt
COPY --from=frontend /src/provider-stt/frontend/dist /srv/www
ENV LISTEN_ADDR=0.0.0.0:8080 \
    STATIC_DIR=/srv/www \
    LD_LIBRARY_PATH=/usr/local/lib
# The uid the system's data dirs belong to (its default).
USER app
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/brxsys-provider-stt"]
