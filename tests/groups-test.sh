#!/bin/bash
# Round 26 (D-R4): a drop-in home and two more nodes on localhost, then tests/groups_files.py: a
# storage group of the three (2 + 1), admin's home moved into it, read, a node killed, read and
# written all the same, moved back.
#   tests/groups-test.sh target/release/osada   (as root; D=/root/t-groups, removed after)
set -u
D=/root/t-groups; B=$(realpath "$1"); HTTP=18931; LINK=18932
HERE=$(dirname "$(realpath "$0")")
rm -rf $D; mkdir -p $D/home
OSADA_DATA=$D/home OSADA_BIND=127.0.0.1:$HTTP OSADA_LINK_BIND=127.0.0.1:$LINK OSADA_NODE=home $B serve >$D/home.log 2>&1 & HP=$!
for i in $(seq 60); do [ -f $D/home/node/first-admin ] && break; sleep 1; done
pids=()
port=18933
for n in n2 n3; do
  T=$($B token --data $D/home/node --node $n --roles blob 2>/dev/null)
  $B join --data $D/$n --node $n --token "$T" --peer home@127.0.0.1:$LINK >$D/join-$n.log 2>&1
  $B serve --data $D/$n --listen 127.0.0.1:$port --peer home@127.0.0.1:$LINK >$D/$n.log 2>&1 &
  pids+=($!); eval "pid_$n=$!"
  port=$((port + 1))
done
PW=$(sed -n 's/.*password: *//p' $D/home/node/first-admin)
OSADA_BIN=$B N3_CMD="$B serve --data $D/n3 --listen 127.0.0.1:18934 --peer home@127.0.0.1:$LINK" N3_PID=$pid_n3 python3 -I "$HERE/groups_files.py" http://127.0.0.1:$HTTP admin "$PW" $D; R=$?
kill $HP "${pids[@]}" 2>/dev/null; wait 2>/dev/null
[ $R = 0 ] && rm -rf $D || echo "logs in $D"
exit $R
