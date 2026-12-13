#!/bin/bash
# Modules' permissions (Round 52): a fresh node of this build alone in a network namespace, then
# tests/ui_permissions.py in headless Chromium. As root:
#
#   unshare --net --fork tests/permissions.sh target/release/osada
set -u
B=$(realpath "$1"); HERE=$(dirname "$(realpath "$0")"); D=$(mktemp -d /var/tmp/perm-XXXXXX)
ip link set lo up
"$B" init --data "$D/node" --node permtest > /dev/null
"$B" serve --data "$D/node" --listen 127.0.0.1:47301 --http 127.0.0.1:18301 > "$D/node.log" 2>&1 & NP=$!
for _ in $(seq 1 100); do [ -s "$D/node/first-admin" ] && break; sleep 0.2; done
python3 -I "$HERE/ui_permissions.py" "$D/node" http://127.0.0.1:18301; R=$?
kill $NP; wait 2>/dev/null
[ $R = 0 ] && rm -rf "$D" || echo "logs in $D"
exit $R
