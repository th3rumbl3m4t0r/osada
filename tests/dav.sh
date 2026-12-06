#!/bin/bash
# Round 40: WebDAV and locks (tests/dav.py) against a new osada of its own
#   tests/dav.sh [the osada binary]
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
D=/root/t-dav; B=${1:-$HERE/../target/release/osada}; HTTP=18971
rm -rf $D; mkdir -p $D/home
OSADA_DATA=$D/home OSADA_BIND=127.0.0.1:$HTTP OSADA_LINK_BIND=127.0.0.1:18970 OSADA_NODE=home $B serve >$D/home.log 2>&1 & HP=$!
for i in $(seq 60); do [ -f $D/home/node/first-admin ] && break; sleep 1; done
sleep 2
PW=$(sed -n 's/.*password: *//p' $D/home/node/first-admin)
python3 -I $HERE/dav.py http://127.0.0.1:$HTTP admin "$PW"; R=$?
kill $HP; wait 2>/dev/null
[ $R = 0 ] && rm -rf $D || tail -20 $D/home.log
exit $R
