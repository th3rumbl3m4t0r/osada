#!/bin/bash
# Round 26's end (D-R5): the files service on three nodes behind an edge, on localhost
# (tests/spread.py: replicas, reads spread, read-your-writes, a home on another node's disk, the
# leader killed and back, make leader, admin → files in a browser).
#   tests/spread-test.sh target/release/osada   (as root; /root/t-spread, removed after)
exec python3 -I "$(dirname "$(realpath "$0")")/spread.py" "$(realpath "$1")"
