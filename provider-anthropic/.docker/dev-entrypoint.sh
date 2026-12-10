#!/usr/bin/env bash
set -euo pipefail

cleanup() {
    trap - EXIT TERM INT
    kill 0 2>/dev/null || true
}
trap cleanup EXIT TERM INT

# /app is the repo root (a pnpm workspace); install only the frontend and what it uses (ui-kit).
cd /app
lock_hash="$(cat pnpm-lock.yaml package.json ui-kit/package.json client/package.json provider-anthropic/frontend/package.json | sha256sum | cut -d' ' -f1)"
if [[ ! -f node_modules/.provider-anthropic-lock-hash || "$(cat node_modules/.provider-anthropic-lock-hash)" != "${lock_hash}" ]]; then
    echo "[dev] installing frontend dependencies"
    # No TTY to confirm on, so let pnpm rebuild node_modules when its layout changes.
    pnpm install --filter 'brxsys-provider-anthropic-frontend...' --config.confirmModulesPurge=false
    echo "${lock_hash}" > node_modules/.provider-anthropic-lock-hash
fi

(cd /app/provider-anthropic/frontend && exec pnpm dev) &
(cd /app/provider-anthropic/backend && exec watchexec --restart --watch src --watch Cargo.toml --watch Cargo.lock --watch ../../agent/provider-api/src -- cargo run) &

wait -n
