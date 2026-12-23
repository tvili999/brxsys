#!/bin/bash
# Prepares a "Debian 13 desktop" container (environment-incus) for computer use. Run as root in it;
# safe to run again, and run again it updates the scripts. Expects `desk` and `web` next to it
# (the package serves the three as one archive, see the skill). Installs what they need, puts them
# in /usr/local/bin, and makes every Chromium on the desktop answer CDP on localhost only.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
id desktop >/dev/null 2>&1 && systemctl cat desktop >/dev/null 2>&1 || {
  echo "this isn't a desktop container (no 'desktop' user or service)" >&2; exit 1; }
export DEBIAN_FRONTEND=noninteractive
packages=(xdotool scrot xclip wmctrl x11-utils python3-venv mousepad)
if ! dpkg -s "${packages[@]}" >/dev/null 2>&1; then
  apt-get update -qq
  apt-get install -y -qq --no-install-recommends "${packages[@]}" >/dev/null
fi
venv=/opt/computer-use/venv
[ -x "$venv/bin/pip" ] || python3 -m venv "$venv"
# Only the client: it attaches to the installed Chromium, so no browser is downloaded.
"$venv/bin/python" -c 'import playwright' 2>/dev/null || "$venv/bin/pip" install -q playwright
# Older copies (from an earlier version of the package) are replaced.
updated=()
for script in desk web; do
  [ -e "/usr/local/bin/$script" ] && ! cmp -s "$here/$script" "/usr/local/bin/$script" && updated+=("$script")
done
install -m 755 "$here/desk" "$here/web" /usr/local/bin/
# Debian's chromium reads these at every start, also from the desktop's menu. Chromium refuses the
# port with its default profile, so it gets one of its own.
cat > /etc/chromium.d/computer-use <<'E'
export CHROMIUM_FLAGS="$CHROMIUM_FLAGS --remote-debugging-port=9222 --user-data-dir=$HOME/.config/chromium-computer-use --no-first-run --no-default-browser-check --password-store=basic"
E
# With xfwm4's compositing the screen stays one update behind until something else changes, so
# screenshots (and the Screen tab) show the state before. Takes effect at once, and is kept.
runuser -u desktop -- env HOME=/home/desktop DISPLAY=:1 XDG_RUNTIME_DIR=/run/user/1000 \
  DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus \
  xfconf-query -c xfwm4 -p /general/use_compositing -n -t bool -s false
if [ ${#updated[@]} -gt 0 ]; then
  echo "ready: desk, web (updated: ${updated[*]})"
else
  echo "ready: desk, web"
fi
