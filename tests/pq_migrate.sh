#!/bin/bash
# Round 60: a cluster's move to the post-quantum certificates, as on the live cluster, on localhost:
# two nodes on P-256 (a: the CA's node, b), then
#   1. pq-init on a; pq-trust on b; restart both (they trust both CAs)
#   2. pq-request / pq-sign / pq-install for b and a; restart (they show ML-DSA-87 certificates)
#   3. links again: McEliece keys fetched, links dialed with X25519 + ML-KEM-1024 + McEliece
#   4. OSADA_PKI=pq-only OSADA_LINK_PQ=require: the P-256 CA no longer trusted; links still up
#   5. a third node joins with a token (its fingerprint the post-quantum CA's)
#   6. ca.key removed from a: a token still; a fourth node joins, gets its ML-DSA-87 certificate at
#      the join and links with McEliece under pq-only
#   tests/pq_migrate.sh target/release/osada   (as root; T=/root/t-pqmig, removed when all is well)
set -u
BIN=$(realpath "$1"); T=${T:-/root/t-pqmig}
rm -rf "$T"; mkdir -p "$T"
fail() { echo "FAIL $*"; kill $(jobs -p) 2>/dev/null; wait 2>/dev/null; echo "logs in $T"; exit 1; }
ok() { echo "ok   $*"; }
ENV=()
start_a() { env "${ENV[@]}" "$BIN" serve --data "$T/a" --listen 127.0.0.1:47821 --http 127.0.0.1:18821 >> "$T/a.log" 2>&1 & A=$!; }
start_b() { env "${ENV[@]}" "$BIN" serve --data "$T/b" --listen 127.0.0.1:47822 --peer pa@127.0.0.1:47821 >> "$T/b.log" 2>&1 & B=$!; }
stop() { kill $A $B 2>/dev/null; wait $A $B 2>/dev/null; }
mark() { echo "=== $*" >> "$T/a.log"; echo "=== $*" >> "$T/b.log"; }
linked() { # a log line "links: <id> <ms>" in b's log after the last mark
    for _ in $(seq 1 ${2:-60}); do
        awk '/^=== /{p=0} /^=== '"$1"'/{p=1} p' "$T/b.log" | grep -qE "^links: [0-9a-f-]+ [0-9.]+ ms" && return 0
        sleep 0.5
    done
    return 1
}
"$BIN" init --data "$T/a" --node pa > /dev/null || fail init
mark start; start_a; sleep 1
TOKEN=$("$BIN" token --data "$T/a" --node pb --roles store 2>/dev/null)
"$BIN" join --data "$T/b" --node pb --token "$TOKEN" --peer pa@127.0.0.1:47821 > "$T/join.log" 2>&1 || fail "join b"
start_b
linked start || fail "P-256 link"
ok "two nodes on P-256 linked"
stop

"$BIN" pki pq-init --data "$T/a" > "$T/pqinit.log" 2>&1 || fail "pq-init: $(cat "$T/pqinit.log")"
"$BIN" pki pq-trust --data "$T/b" --file "$T/a/tls/ca-pq.crt" > /dev/null || fail "pq-trust"
mark trust; start_a; start_b
linked trust || fail "link while trusting both"
ok "step 1: both trust both CAs, linked"
stop

for n in b a; do
    "$BIN" pki pq-request --data "$T/$n" > "$T/req-$n.json" 2>/dev/null || fail "pq-request $n"
    "$BIN" pki pq-sign --data "$T/a" --file "$T/req-$n.json" > "$T/grant-$n.json" 2>/dev/null || fail "pq-sign $n"
    "$BIN" pki pq-install --data "$T/$n" --file "$T/grant-$n.json" > /dev/null || fail "pq-install $n"
done
"$BIN" pki status --data "$T/b" > "$T/status-b.txt"
grep -q "node-pq.crt: CN=.*ML-DSA-87; signed with SLH-DSA-SHA2-256s" "$T/status-b.txt" || fail "status: $(cat "$T/status-b.txt")"
ok "step 2: ML-DSA-87 certificates from the SLH-DSA CA installed"
mark pq; start_a; start_b
linked pq || fail "link with post-quantum certificates"
for _ in $(seq 1 60); do grep -q "link to .*X25519 + ML-KEM-1024 + Classic McEliece" "$T/b.log" && break; sleep 0.5; done
grep -q "link to .*X25519 + ML-KEM-1024 + Classic McEliece" "$T/b.log" || fail "no McEliece link"
ok "step 3: links with post-quantum certificates; b dialed a with X25519 + ML-KEM-1024 + Classic McEliece"
stop

ENV=(OSADA_PKI=pq-only OSADA_LINK_PQ=require)
mark only; start_a; start_b
linked only || fail "link with pq-only"
for _ in $(seq 1 60); do awk '/^=== only/{p=1} p' "$T/b.log" | grep -q "X25519 + ML-KEM-1024 + Classic McEliece" && break; sleep 0.5; done
awk '/^=== only/{p=1} p' "$T/b.log" | grep -q "X25519 + ML-KEM-1024 + Classic McEliece" || fail "pq-only: no McEliece link (its key kept)"
ok "step 4: OSADA_PKI=pq-only OSADA_LINK_PQ=require: linked, with McEliece from the start (key kept)"

TOKEN=$("$BIN" token --data "$T/a" --node pc --roles store 2>/dev/null)
env "${ENV[@]}" "$BIN" join --data "$T/c" --node pc --token "$TOKEN" --peer pa@127.0.0.1:47821 > "$T/join-c.log" 2>&1 || fail "join c: $(cat "$T/join-c.log")"
[ -f "$T/c/tls/ca-pq.crt" ] || fail "c has no ca-pq.crt"
ok "step 5: a third node joined (token for the post-quantum CA; it trusts it from the start)"
stop

mv "$T/a/tls/ca.key" "$T/ca.key.away"
mark nokey; start_a; sleep 1
TOKEN=$("$BIN" token --data "$T/a" --node pd --roles store 2>"$T/token-d.log") || fail "token without ca.key: $(cat "$T/token-d.log")"
env "${ENV[@]}" "$BIN" join --data "$T/d" --node pd --token "$TOKEN" --peer pa@127.0.0.1:47821 > "$T/join-d.log" 2>&1 || fail "join d: $(tail -3 "$T/join-d.log")"
[ -f "$T/d/tls/node-pq.crt" ] && [ -f "$T/d/tls/mce.key" ] || fail "d has no post-quantum certificate"
env "${ENV[@]}" "$BIN" serve --data "$T/d" --listen 127.0.0.1:47824 --peer pa@127.0.0.1:47821 >> "$T/d.log" 2>&1 & D=$!
for _ in $(seq 1 120); do grep -q "X25519 + ML-KEM-1024 + Classic McEliece" "$T/d.log" && grep -qE "^links: [0-9a-f-]+ [0-9.]+ ms" "$T/d.log" && break; sleep 0.5; done
grep -qE "^links: [0-9a-f-]+ [0-9.]+ ms" "$T/d.log" || fail "d did not link"
grep -q "X25519 + ML-KEM-1024 + Classic McEliece" "$T/d.log" || fail "d: no McEliece link"
ok "step 6: the P-256 CA key gone: a token still, a fourth node joined with its ML-DSA-87 certificate, linked with McEliece"
kill $D 2>/dev/null; wait $D 2>/dev/null
stop
rm -rf "$T"
echo "all ok"
