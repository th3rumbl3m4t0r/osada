#!/bin/bash
# Round 26 (D-R1, D-R2): four nodes of this build on localhost: home (home, its pages), two gateways
# (gw1, gw2) and a branch office (branch) that dials only the gateways; then tests/routes.py: node
# control makes branch "no default route" with uplinks gw1 then gw2; home reaches branch through gw1;
# gw1 stops; through gw2; the painter's menus change uplinks and a link's use.
#   tests/routes-test.sh target/release/osada   (as root; T=/root/t-routes, removed after)
set -u
BIN=$(realpath "$1"); HERE=$(dirname "$(realpath "$0")"); T=${T:-/root/t-routes}
rm -rf "$T"; mkdir -p "$T"
"$BIN" init --data "$T/home" --node home > /dev/null
"$BIN" serve --data "$T/home" --listen 127.0.0.1:47821 --http 127.0.0.1:18821 > "$T/home.log" 2>&1 &
home=$!
sleep 1
pids=()
port=47822
for n in gw1 gw2 branch; do
  TOKEN=$("$BIN" token --data "$T/home" --node $n --roles store)
  "$BIN" join --data "$T/$n" --node $n --token "$TOKEN" --peer home@127.0.0.1:47821 > "$T/join-$n.log" 2>&1
  case $n in
    branch) peers="--peer gw1@127.0.0.1:47822 --peer gw2@127.0.0.1:47823" ;;
    *) peers="--peer home@127.0.0.1:47821" ;;
  esac
  "$BIN" serve --data "$T/$n" --listen 127.0.0.1:$port $peers > "$T/$n.log" 2>&1 &
  pids+=($!)
  eval "pid_$n=$!"
  port=$((port + 1))
done
for _ in $(seq 1 100); do [ -s "$T/home/first-admin" ] && break; sleep 0.2; done
GW1_PID=$pid_gw1 python3 -I "$HERE/routes.py" "$T/home" http://127.0.0.1:18821
rc=$?
kill $home "${pids[@]}" 2>/dev/null; wait 2>/dev/null
[ $rc = 0 ] && rm -rf "$T" || echo "logs in $T"
exit $rc
