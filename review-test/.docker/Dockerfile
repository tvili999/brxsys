# syntax=docker/dockerfile:1

# The Rust toolchain, pinned: a new rustc invalidates the whole cached target dir (a cold build of
# every crate), so it changes only when bumped here, in every release Dockerfile at once.
ARG RUST_VERSION=1.100

# Release image: static musl binary on a minimal Alpine base. This is the image
# in the .brx package (scripts/build-brx.sh).
#
# Multi-platform without emulation: every stage that runs commands runs on the build platform, the
# backend is cross-compiled, and the target-platform stage only copies files in.

# Build context is the repo root, for the provider API crate.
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
# The backend uses the provider API by path, so each keeps its place in the repo.
COPY merge-requests/provider-api/ /src/merge-requests/provider-api/
COPY review-test/backend/ /src/review-test/backend/
WORKDIR /src/review-test/backend
# The caches are per arch, as both platforms may build at once. Cargo's own lock is outside the
# registry mount, so it's locked here, or parallel builds race unpacking the same crates.
RUN --mount=type=cache,id=cargo-registry-${TARGETARCH},target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,id=review-test-target-${TARGETARCH},target=/src/review-test/backend/target \
    --mount=type=cache,id=zig-${TARGETARCH},target=/root/.cache \
    cargo zigbuild --release --locked --target "$(cat /rust-target)" \
 && cp "target/$(cat /rust-target)/release/brxsys-review-test" /brxsys-review-test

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
COPY --from=backend /brxsys-review-test /usr/local/bin/brxsys-review-test
ENV LISTEN_ADDR=0.0.0.0:8080
# The uid the system's data dirs belong to (its default).
USER app
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/brxsys-review-test"]
