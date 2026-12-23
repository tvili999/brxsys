#!/bin/sh
# The checks a change must pass before it's merged. CI (.github/workflows/checks.yml) runs the same.
#
# Usage: scripts/check.sh rust [crate dir]...   cargo test and clippy (all crates by default)
#        scripts/check.sh frontend              type check, lint, unit tests and build, of all of them
#        scripts/check.sh crates                the crate dirs, as a JSON array
#
# Needs cargo with clippy, or node with corepack. Installs node_modules in the repo, so on a
# machine that also runs the dev containers, run it on a copy of the repo.
set -eu
cd "$(dirname "$0")/.."

crates() { find . -name Cargo.toml -not -path '*/node_modules/*' -not -path '*/target/*' | sed 's|^\./||; s|/Cargo.toml$||' | sort; }

case ${1:-} in
crates)
    crates | awk '{ printf "%s\"%s\"", (NR > 1 ? "," : "["), $0 } END { print "]" }'
    ;;
rust)
    shift
    [ $# -gt 0 ] || set -- $(crates)
    failed=
    for crate; do
        echo "== $crate"
        # Libraries have no lock file.
        locked=; [ -f "$crate/Cargo.lock" ] && locked=--locked
        (cd "$crate" && cargo test $locked && cargo clippy $locked --all-targets) || failed="$failed $crate"
    done
    [ -z "$failed" ] || { echo "failed:$failed" >&2; exit 1; }
    ;;
frontend)
    pnpm install --frozen-lockfile
    failed=
    pnpm -r --no-bail --if-present run lint || failed="$failed lint"
    pnpm -r --no-bail --if-present run typecheck || failed="$failed typecheck"
    pnpm -r --no-bail --if-present run test || failed="$failed test"
    pnpm -r --no-bail --if-present run build || failed="$failed build"
    [ -z "$failed" ] || { echo "failed:$failed" >&2; exit 1; }
    ;;
*)
    sed -n '2,9s/^# \{0,1\}//p' "$0" >&2
    exit 2
    ;;
esac
