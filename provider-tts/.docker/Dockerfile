# syntax=docker/dockerfile:1

# The Rust toolchain, pinned: a new rustc invalidates the whole cached target dir (a cold build of
# every crate), so it changes only when bumped here, in every release Dockerfile at once.
ARG RUST_VERSION=1.100

# Release image: the backend, ONNX Runtime, espeak-ng and the prebuilt frontend on a slim Debian,
# since ONNX Runtime's own builds need glibc and libstdc++. This is the image in the .brx package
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
COPY provider-tts/frontend/ provider-tts/frontend/
RUN --mount=type=cache,target=/pnpm-store \
    pnpm install --offline --frozen-lockfile --store-dir /pnpm-store --filter brxsys-provider-tts-frontend... \
 && pnpm --filter brxsys-provider-tts-frontend build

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
COPY provider-tts/provider-api/ /src/provider-tts/provider-api/
COPY provider-tts/backend/ /src/provider-tts/backend/
WORKDIR /src/provider-tts/backend
# The caches are per arch, as both platforms may build at once. Cargo's own lock is outside the
# registry mount, so it's locked here, or parallel builds race unpacking the same crates.
RUN --mount=type=cache,id=cargo-registry-${TARGETARCH},target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,id=provider-tts-target-${TARGETARCH},target=/src/provider-tts/backend/target \
    --mount=type=cache,id=zig-${TARGETARCH},target=/root/.cache \
    cargo zigbuild --release --locked --target "$(cat /rust-target).2.28" \
 && cp "target/$(cat /rust-target)/release/brxsys-provider-tts" /brxsys-provider-tts

# ONNX Runtime, which runs the voices: Microsoft's build, one shared library.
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

# espeak-ng, which turns text into phonemes: the commit that Piper 1.9.2 builds in, as the voices
# learned its phonemes. Debian's has another version, without the function Piper added.
# Only what makes phonemes is built, and not the big extra dictionaries for Chinese and Russian. The
# sonic library, which its build would fetch otherwise, isn't used.
FROM --platform=$BUILDPLATFORM debian:trixie-slim AS espeak-source
ARG ESPEAK_NG_COMMIT=724808c5a83f9ef95fdd0db886ba7ba537ff224a
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates cmake g++ git make
WORKDIR /src
RUN git init -q . \
 && git fetch -q --depth 1 https://github.com/espeak-ng/espeak-ng.git "${ESPEAK_NG_COMMIT}" \
 && git checkout -q FETCH_HEAD
ENV ESPEAK_FLAGS="-DCMAKE_BUILD_TYPE=Release -DBUILD_SHARED_LIBS=ON -DENABLE_TESTS=OFF -DUSE_ASYNC=OFF -DUSE_MBROLA=OFF -DUSE_LIBSONIC=OFF -DUSE_LIBPCAUDIO=OFF -DUSE_KLATT=OFF -DUSE_SPEECHPLAYER=OFF -DEXTRA_cmn=OFF -DEXTRA_ru=OFF -DSONIC_LIB=unused -DSONIC_INC=/unused"

# Its data, which it compiles itself, is the same for every platform.
FROM espeak-source AS espeak-data
RUN cmake -B /build ${ESPEAK_FLAGS} \
 && cmake --build /build -j "$(nproc)" --target data

FROM espeak-source AS espeak
ARG BUILDARCH
ARG TARGETARCH
RUN case "${TARGETARCH}" in \
        "${BUILDARCH}") cross= ;; \
        amd64) cross=x86_64-linux-gnu ;; \
        arm64) cross=aarch64-linux-gnu ;; \
        *) echo "unsupported platform: ${TARGETARCH}" >&2; exit 1 ;; \
    esac \
 && if [ -n "${cross}" ]; then \
        apt-get install -y --no-install-recommends "crossbuild-essential-${TARGETARCH}" \
     && set -- -DCMAKE_SYSTEM_NAME=Linux "-DCMAKE_C_COMPILER=${cross}-gcc" "-DCMAKE_CXX_COMPILER=${cross}-g++"; \
    fi \
 && cmake -B /build ${ESPEAK_FLAGS} "$@" \
 && cmake --build /build -j "$(nproc)" --target espeak-ng \
 && install -D -m 755 /build/src/libespeak-ng/libespeak-ng.so.1 /out/lib/libespeak-ng.so.1 \
 && install -D -m 644 -t /out/share/doc/espeak-ng COPYING COPYING.*
COPY --from=espeak-data /build/espeak-ng-data /out/share/espeak-ng-data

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
COPY --from=espeak /out/ /usr/local/
COPY provider-tts/LICENSE.piper /usr/local/share/doc/piper/LICENSE
COPY --from=backend /brxsys-provider-tts /usr/local/bin/brxsys-provider-tts
COPY --from=frontend /src/provider-tts/frontend/dist /srv/www
ENV LISTEN_ADDR=0.0.0.0:8080 \
    STATIC_DIR=/srv/www \
    ORT_DYLIB_PATH=/usr/local/lib/libonnxruntime.so \
    ESPEAK_DYLIB_PATH=/usr/local/lib/libespeak-ng.so.1 \
    ESPEAK_DATA_DIR=/usr/local/share/espeak-ng-data
# The uid the system's data dirs belong to (its default).
USER app
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/brxsys-provider-tts"]
