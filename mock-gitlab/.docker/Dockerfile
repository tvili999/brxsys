# Runs the mock GitLab. The build context is mock-gitlab/.
FROM rust:1.100-alpine AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY . .
RUN --mount=type=cache,id=cargo-registry-mock-gitlab,target=/usr/local/cargo/registry \
    --mount=type=cache,id=mock-gitlab-target,target=/src/target \
    cargo build --locked \
 && cp target/debug/brxsys-mock-gitlab /mock-gitlab

FROM alpine:3
COPY --from=build /mock-gitlab /usr/local/bin/mock-gitlab
USER nobody
ENTRYPOINT ["/usr/local/bin/mock-gitlab"]
