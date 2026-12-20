#!/bin/bash
# The webmail inside osada (Round 51): a real Stalwart (0.16 or 1.x) and a fresh drop-in home of this build, alone in a
# network namespace. Stalwart gets the people's tokens through tests/jmap_shim.py (the token osada
# signs swapped for the test account's password); then tests/ui_webmail.py in headless Chromium, maildot from $T/maildot-webmail-*.zip.
# As root, with $T/dl/stalwart and $T/cred as tests/stalwart-ns.sh:
#
#   T=/root/t-sw unshare --net --fork tests/webmail.sh target/release/osada
set -u
T=${T:-/root/t-sw}; D=$T/wm; ZIP=$(ls $T/maildot-webmail-*.zip | sort -V | tail -1); B=$(realpath "$1"); HERE=$(dirname "$(realpath "$0")"); HTTP=18989
ip link set lo up
rm -rf "$D" && mkdir -p "$D/sw" "$D/home"
printf '{"@type":"RocksDb","path":"%s/sw"}\n' "$D" > "$D/config.json"
STALWART_RECOVERY_ADMIN="$(cat "$T/cred")" "$T/dl/stalwart" --config="$D/config.json" > "$D/stalwart.log" 2>&1 & SP=$!
for _ in $(seq 1 240); do curl -s -o /dev/null http://127.0.0.1:8080/ && break; sleep 0.5; done
(umask 077; head -c 18 /dev/urandom | base64 | tr -d '/+=' > "$D/pw")
python3 -I "$HERE/jmap_shim.py" 8090 http://127.0.0.1:8080 "$D/pw" > "$D/shim.log" 2>&1 & XP=$!
OSADA_DATA=$D/home OSADA_BIND=127.0.0.1:$HTTP OSADA_LINK_BIND=127.0.0.1:18988 OSADA_NODE=home OSADA_PUBLIC_URL=http://127.0.0.1:$HTTP \
	OSADA_STALWART_URL=http://127.0.0.1:8090 OSADA_MAIL_JMAP_URL=http://127.0.0.1:8090 OSADA_OIDC_ISSUER=http://127.0.0.1:$HTTP OSADA_MAILDOT_ZIP=$ZIP "$B" serve > "$D/home.log" 2>&1 & HP=$!
for _ in $(seq 60); do [ -f "$D/home/node/first-admin" ] && break; sleep 1; done
mkdir -p -m 700 "$D/home/node/mail"
(umask 077; printf 'Basic %s\n' "$(base64 -w0 < "$T/cred")" > "$D/home/node/mail/stalwart.auth")
python3 -I "$HERE/ui_webmail.py" http://127.0.0.1:$HTTP "$D" "$T/cred"; R=$?
kill $HP $XP $SP 2>/dev/null; wait 2>/dev/null
[ $R = 0 ] || echo "logs in $D"
exit $R
