#!/bin/bash
# Sets up the desktop of a desktop container (see vms.rs): an XFCE desktop with Chromium, logged in
# as the user `desktop`, on a TigerVNC X server that serves it only on the unix socket
# /run/desktop/vnc.sock, which the container's proxy device hands to the package. Run as root after
# the container's first start, and again when the package restarted in the middle of it: everything
# here can be done twice. Its output goes to /var/log/brx-desktop-setup.log, whose end the package
# shows when it fails.
set -euo pipefail

exec >>/var/log/brx-desktop-setup.log 2>&1
echo "== $(date -Is) setting up the desktop"

# One run at a time: an earlier one may still be going (the package restarted meanwhile).
exec 9>/run/brx-desktop-setup.lock
flock 9

export DEBIAN_FRONTEND=noninteractive

# The network may not be up yet right after the first start.
for _ in $(seq 60); do
    getent hosts deb.debian.org >/dev/null && break
    sleep 1
done

# A slow or flaky network right after the start shouldn't fail the setup: each apt step is tried a
# few times, with a pause between.
apt_get() {
    local attempt
    for attempt in 1 2 3 4 5; do
        apt-get -o DPkg::Lock::Timeout=300 -o Acquire::Retries=3 "$@" && return 0
        echo "apt-get $1 failed (attempt ${attempt})"
        sleep $((attempt * 5))
    done
    return 1
}
apt_get update
# Noto covers the scripts DejaVu doesn't (other scripts were boxes without it), CJK and emoji too.
apt_get install -y --no-install-recommends \
    tigervnc-standalone-server xfce4 xfce4-terminal dbus-x11 dbus-user-session chromium xauth sudo \
    fonts-noto-core fonts-noto-cjk fonts-noto-color-emoji procps
apt_get clean

if ! id desktop >/dev/null 2>&1; then
    if getent passwd 1000 >/dev/null; then
        useradd --create-home --shell /bin/bash desktop
    else
        useradd --create-home --shell /bin/bash --uid 1000 desktop
    fi
fi
echo 'desktop ALL=(ALL) NOPASSWD:ALL' >/etc/sudoers.d/desktop
chmod 0440 /etc/sudoers.d/desktop

mkdir -p /usr/local/lib/brx-desktop
cat >/usr/local/lib/brx-desktop/run <<'EOF'
#!/bin/bash
# The desktop: the X server, and XFCE on it. When either ends, this does too, and systemd starts
# both again.
display=:1
lock=/tmp/.X1-lock
# What a killed X server left behind would keep the new one from starting.
if [[ -e "${lock}" ]] && ! kill -0 "$(tr -d ' ' <"${lock}")" 2>/dev/null; then
    rm -f "${lock}" /tmp/.X11-unix/X1
fi
rm -f /run/desktop/vnc.sock

# -noreset: without it, X resets when its first client goes, and XFCE doesn't stay up.
Xtigervnc "${display}" -geometry 1280x800 -depth 24 -desktop "$(hostname)" \
    -SecurityTypes None -rfbport -1 -rfbunixpath /run/desktop/vnc.sock \
    -nolisten tcp -AlwaysShared -noreset &
x=$!
for _ in $(seq 50); do
    [[ -S /tmp/.X11-unix/X1 ]] && break
    kill -0 "${x}" 2>/dev/null || exit 1
    sleep 0.2
done
export DISPLAY="${display}"
# No screen saver or blanking: it's looked at from the Screen tab.
xset s off s noblank -dpms || true
startxfce4 &
wait -n
exit 1
EOF
chmod 0755 /usr/local/lib/brx-desktop/run

# Run as root before the desktop starts and after it ends. The service's login session (PAMName)
# makes logind move X and XFCE into a session scope of their own, outside the service's cgroup, so
# stopping the service doesn't end them: an X server left over would hold the display, and the new
# one would fail to start again and again. So end the desktop user's sessions, and whatever of the
# user is still running (but its systemd --user), and wait until they're gone.
cat >/usr/local/lib/brx-desktop/clean <<'EOF'
#!/bin/bash
for session in $(loginctl show-user desktop --property=Sessions --value 2>/dev/null); do
    loginctl terminate-session "${session}" 2>/dev/null || true
done
leftovers() {
    pgrep -u desktop | while read -r pid; do
        grep -q 'user@[0-9]*\.service' "/proc/${pid}/cgroup" 2>/dev/null || echo "${pid}"
    done
}
for signal in TERM TERM TERM KILL KILL KILL KILL; do
    pids=$(leftovers)
    [[ -z "${pids}" ]] && break
    # shellcheck disable=SC2086
    kill "-${signal}" ${pids} 2>/dev/null || true
    sleep 1
done
rm -f /tmp/.X1-lock /tmp/.X11-unix/X1
exit 0
EOF
chmod 0755 /usr/local/lib/brx-desktop/clean

# No lock screen in XFCE either (the session's own settings, as the user's defaults).
mkdir -p /etc/xdg/xfce4/xfconf/xfce-perchannel-xml
cat >/etc/xdg/xfce4/xfconf/xfce-perchannel-xml/xfce4-screensaver.xml <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<channel name="xfce4-screensaver" version="1.0">
  <property name="saver" type="empty">
    <property name="enabled" type="bool" value="false"/>
  </property>
  <property name="lock" type="empty">
    <property name="enabled" type="bool" value="false"/>
  </property>
</channel>
EOF

# No compositing in xfwm4: with it (and its vblank) on Xtigervnc the screen stays one update behind
# until something else changes, so typed text showed up late on the Screen tab and in screenshots.
cat >/etc/xdg/xfce4/xfconf/xfce-perchannel-xml/xfwm4.xml <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<channel name="xfwm4" version="1.0">
  <property name="general" type="empty">
    <property name="use_compositing" type="bool" value="false"/>
  </property>
</channel>
EOF

cat >/etc/systemd/system/desktop.service <<'EOF'
[Unit]
Description=The desktop, served as VNC on /run/desktop/vnc.sock
After=network.target systemd-user-sessions.service
StartLimitIntervalSec=0

[Service]
User=desktop
PAMName=login
RuntimeDirectory=desktop
RuntimeDirectoryMode=0700
WorkingDirectory=~
Environment=LANG=C.UTF-8
# A crash, or a restart, ends all of it (the X server too) before it starts again: what's in the
# login session's scope isn't in the unit's cgroup, so `clean` ends that (as root, with +).
ExecStartPre=+/usr/local/lib/brx-desktop/clean
ExecStart=/usr/local/lib/brx-desktop/run
ExecStopPost=+/usr/local/lib/brx-desktop/clean
KillMode=control-group
TimeoutStopSec=10
Restart=always
RestartSec=2

[Install]
WantedBy=multi-user.target
EOF

systemctl daemon-reload
systemctl enable desktop.service
systemctl restart desktop.service

# Done once the desktop serves its screen.
for _ in $(seq 60); do
    if [[ -S /run/desktop/vnc.sock ]]; then
        echo "== $(date -Is) the desktop is up"
        exit 0
    fi
    sleep 1
done
echo "the desktop didn't start:"
journalctl -u desktop.service -n 20 --no-pager || true
exit 1
