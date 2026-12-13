#!/bin/bash
# osada desktop's test of its synced folders (Round 57) in a Rocky Linux 9 container (Xvfb): the
# desktop RPM and osada-sync's, an osada drop-in in the same container, the app set to it;
# desktop/test_sync.js signs in and uses settings → synced folders.
#   desktop/test-sync.sh <the desktop RPM> <osada-sync's RPM> <osada binary>
# IMAGE=<another image>. OSADA_DESKTOP_TREE=<a desktop/ folder>: its main.js, preload-*.js, lib/ and ui/ over the RPM's
# (a change tried before a build).
set -euo pipefail
RPM=$(realpath "$1"); SYNC=$(realpath "$2"); BIN=$(realpath "$3"); HERE=$(cd "$(dirname "$0")" && pwd)
TREE=$(realpath "${OSADA_DESKTOP_TREE:-$HERE}")
podman run --rm -e RPM_NAME="$(basename "$RPM")" -e SYNC_NAME="$(basename "$SYNC")" -e OVER="${OSADA_DESKTOP_TREE:+1}" \
	-v "$(dirname "$RPM"):/rpm:ro,Z" -v "$(dirname "$SYNC"):/sync:ro,Z" -v "$HERE:/t:ro,Z" -v "$TREE:/tree:ro,Z" \
	-v "$BIN:/x/osada:ro,Z" "${IMAGE:-docker.io/rockylinux/rockylinux:9}" bash -c '
set -e
dnf -q -y install epel-release >/dev/null 2>&1 || true
dnf -q -y module enable nodejs:22 >/dev/null 2>&1 || true
dnf -q -y install "/rpm/$RPM_NAME" "/sync/$SYNC_NAME" xorg-x11-server-Xvfb nodejs procps-ng >/dev/null 2>&1
if [ -n "$OVER" ]; then
  A=/opt/osada-desktop/resources/app
  cp /tree/main.js /tree/preload-*.js $A/ && cp -r /tree/lib/. $A/lib/ && cp -r /tree/ui/. $A/ui/
fi
D=/tmp/srv; mkdir -p $D/home
OSADA_DATA=$D/home OSADA_BIND=127.0.0.1:18983 OSADA_LINK_BIND=127.0.0.1:18984 OSADA_NODE=home /x/osada serve >$D/osada.log 2>&1 &
for i in $(seq 60); do [ -f $D/home/node/first-admin ] && break; sleep 1; done
PW=$(sed -n "s/.*password: *//p" $D/home/node/first-admin)
for n in osada osada-desktop; do mkdir -p ~/.config/$n; echo "{\"server\": \"http://127.0.0.1:18983\", \"recent\": []}" > ~/.config/$n/config.json; done
Xvfb :99 -screen 0 1400x900x24 >/dev/null 2>&1 &
export DISPLAY=:99
osada-desktop --no-sandbox --remote-debugging-port=9222 --remote-allow-origins=* >/tmp/app.log 2>&1 &
set +e
timeout 600 node /t/test_sync.js http://127.0.0.1:18983 admin "$PW" /root/Test-here
R=$?
[ $R = 0 ] || { grep -v dbus /tmp/app.log | tail -12; tail -5 $D/osada.log; timeout 10 osada-sync status 2>&1 | tail -8; }
exit $R
'
