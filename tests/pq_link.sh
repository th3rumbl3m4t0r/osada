#!/bin/bash
# Round 60: node links between this build and others (older osada, ring's X25519 only), and
# OSADA_LINK_PQ=require (hybrid key exchange only).
#   tests/pq_link.sh <ca node's binary> <joining node's binary> [require]   (as root)
# The CA's node (a) runs the first, the joining node (b) the second; with "require", both run
# with OSADA_LINK_PQ=require. Says "link up" or "no link" (from b's view: a call through it).
set -u
A=$(realpath "$1"); B=$(realpath "$2"); REQ=${3:-}
T=${T:-/root/t-pqlink}
rm -rf "$T"; mkdir -p "$T"
env=(); [ "$REQ" = require ] && env=(OSADA_LINK_PQ=require)
"$A" init --data "$T/a" --node pa > /dev/null || exit 2
env "${env[@]}" "$A" serve --data "$T/a" --listen 127.0.0.1:47811 --http 127.0.0.1:18811 > "$T/a.log" 2>&1 &
a=$!
sleep 1
TOKEN=$("$A" token --data "$T/a" --node pb --roles store)
env "${env[@]}" "$B" join --data "$T/b" --node pb --token "$TOKEN" --peer pa@127.0.0.1:47811 > "$T/join.log" 2>&1
joined=$?
env "${env[@]}" "$B" serve --data "$T/b" --listen 127.0.0.1:47812 --peer pa@127.0.0.1:47811 > "$T/b.log" 2>&1 &
b=$!
up=no
for _ in $(seq 1 60); do
    if grep -qE "^links: [0-9a-f-]+ [0-9.]+ ms" "$T/b.log" 2>/dev/null; then up=yes; break; fi
    sleep 0.5
done
echo "$(basename "$A") -> $(basename "$B") ${REQ:-mixed}: join rc=$joined; link: $up"
kill $a $b 2>/dev/null; wait 2>/dev/null
[ "$up" = yes ] && rm -rf "$T" || echo "logs in $T"
[ "$up" = yes ]
