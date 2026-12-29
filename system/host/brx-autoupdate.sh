#!/bin/bash
# brx-autoupdate: keeps a host's brxsys system on the image CI last pushed as :latest (a push to
# main that changes the system), like Watchtower but only for this one compose service, through
# compose (so its stop grace period, healthcheck and settings apply), and with a rollback.
#
# Each run (a systemd user timer, see brx-autoupdate.timer):
#   1. skips while a hold is set (a deploy is running; see `hold` below);
#   2. asks the registry for :latest's digest, without pulling, and stops if the container already
#      runs it, or if that digest failed before;
#   3. pulls it, tags the running image :previous, and recreates the service (`compose up -d`);
#   4. waits for the container to be healthy; if it isn't within 5 min, tags :previous back as
#      :latest, recreates it again and remembers the digest as bad (it's skipped until a newer one).
# Upgrading the system restarts its packages (the VMs they run too).
#
# Usage: brx-autoupdate.sh           one check (what the timer runs)
#        brx-autoupdate.sh hold [s]  hold updates for s seconds (default 3600)
#        brx-autoupdate.sh release   remove the hold
#        brx-autoupdate.sh status    the running image's revision, the hold, the bad digests
# Env: BRXSYS_DIR (default ~/brxsys, with docker-compose.yml), BRXSYS_SERVICE (default system).
# Needs docker with compose and buildx, and a `docker login` to the registry.
#
# Install (as the user that runs the system, with lingering on: `loginctl enable-linger`):
#   install -Dm755 brx-autoupdate.sh ~/.local/bin/brx-autoupdate
#   install -Dm644 -t ~/.config/systemd/user brx-autoupdate.service brx-autoupdate.timer
#   systemctl --user daemon-reload && systemctl --user enable --now brx-autoupdate.timer
# Logs: journalctl --user -u brx-autoupdate
set -uo pipefail

dir=${BRXSYS_DIR:-$HOME/brxsys}
service=${BRXSYS_SERVICE:-system}
state=${XDG_STATE_HOME:-$HOME/.local/state}/brx-autoupdate
mkdir -p "$state"
now=$(date +%s)

held_until() { local t; t=$(cat "$state/hold" 2>/dev/null) && [ "${t:-0}" -gt "$now" ] && echo "$t"; }
revision() { docker image inspect -f '{{index .Config.Labels "org.opencontainers.image.revision"}}' "$1" 2>/dev/null | cut -c1-8; }

case ${1:-run} in
hold)
    echo $((now + ${2:-3600})) > "$state/hold"
    echo "held until $(date -d "@$(cat "$state/hold")")"
    exit 0 ;;
release)
    rm -f "$state/hold"
    echo "released"
    exit 0 ;;
status)
    cd "$dir" || exit 1
    cid=$(docker compose ps -q "$service")
    img=$(docker inspect -f '{{.Image}}' "$cid" 2>/dev/null)
    echo "running: ${img:-none} (revision $(revision "$img"))"
    t=$(held_until) && echo "held until $(date -d "@$t")" || echo "not held"
    [ -s "$state/bad" ] && echo "bad digests:" && cat "$state/bad"
    exit 0 ;;
run) ;;
*) echo "usage: $0 [run|hold [seconds]|release|status]" >&2; exit 2 ;;
esac

exec 9> "$state/lock"
flock -n 9 || { echo "another run is going on"; exit 0; }
if t=$(held_until); then echo "held until $(date -d "@$t"), skipping"; exit 0; fi
rm -f "$state/hold"

cd "$dir" || { echo "no $dir"; exit 1; }
image=$(docker compose config --images "$service" | head -1)
repo=${image%:*}
cid=$(docker compose ps -q "$service")
running=$(docker inspect -f '{{.Image}}' "$cid" 2>/dev/null)
remote=$(docker buildx imagetools inspect "$image" 2>&1 | awk '/^Digest:/ {print $2; exit}')
[ -n "$remote" ] || { echo "couldn't read $image's digest from the registry"; exit 1; }
[ "$remote" = "$running" ] && exit 0
if grep -qx "$remote" "$state/bad" 2>/dev/null; then
    echo "$image is $remote, which failed before; staying on $running"
    exit 0
fi

echo "updating $service: ${running:-none} (revision $(revision "$running")) -> $remote"
docker pull -q "$repo@$remote" >/dev/null || { echo "pull failed"; exit 1; }
docker tag "$repo@$remote" "$image"
echo "new revision: $(revision "$image")"
[ -n "$running" ] && docker tag "$running" "$repo:previous"
docker compose up -d "$service" || echo "compose up failed"

healthy=0
for _ in $(seq 60); do
    sleep 5
    cid=$(docker compose ps -q "$service")
    health=$(docker inspect -f '{{if .State.Health}}{{.State.Health.Status}}{{else}}{{.State.Status}}{{end}}' "$cid" 2>/dev/null)
    case $health in healthy) healthy=1; break ;; running) healthy=1; break ;; esac
done
if [ $healthy = 1 ]; then
    echo "$service is healthy on $remote"
    exit 0
fi

echo "$service isn't healthy on $remote (${health:-gone}); rolling back"
echo "$remote" >> "$state/bad"
docker logs --tail 40 "$cid" 2>&1 | sed 's/^/  | /'
if [ -n "$running" ]; then
    docker tag "$repo:previous" "$image"
    docker compose up -d "$service"
    echo "rolled back to $running"
fi
exit 1
