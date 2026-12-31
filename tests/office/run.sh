#!/bin/bash
# Everything the office's integration promises, tried: the engines against a relay of their own
# (office/*/tests: several people at random, the net going, the file changed underneath), then a real
# osada with browsers (web.py), its pages (app.py) and the native apps under osada's desktop
# program (desk.py). After deploy/craft/craft.sh has built the apps:
#
#   tests/office/run.sh <osada> <osada-desktop> [engines|web|app|desk …]
#
# CRAFT_DIR: craft.sh's (default /home/craft). The pictures and logs are in $CRAFT_DIR/shots.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd); root=$(cd "$here/../.." && pwd)
dir=${CRAFT_DIR:-/home/craft}; image=localhost/osada-office-test:f43
osada=$(realpath "${1:?osada}"); desk=$(realpath "${2:?osada-desktop}"); shift 2
. "$root/deploy/craft/craft.lock"
podman image exists $image || podman build -q -t $image "$here"
mkdir -p "$dir/shots"; bad=0
native=/c/out/native; [ -d "$dir/out/quick/$PIN" ] && [ ! -x "$dir/out/native/wordcraft" ] && native=/c/out/quick/$PIN
one() { # script
  podman run --rm --init --memory "${MEM:-6g}" --cpus "${CPUS:-3}" -v "$dir:/c:z" -v "$root/tests:/t:ro,z" -v "$osada:/x/osada:ro,z" -v "$desk:/x/osada-desktop:ro,z" \
    -e OSADA_BIN=/x/osada -e OSADA_DESKTOP=/x/osada-desktop -e OSADA_APPS="${OSADA_APPS:-$native}" -e OSADA_TEST_OUT=/c/shots $image python3 -I /t/office/$1 </dev/null
}
for w in "${@:-engines web app desk}"; do for x in $w; do
  echo "== $x"
  case $x in
    engines) for a in word grid deck; do RUST_TEST_THREADS=$([ $a = deck ] && echo 1 || echo 3) "$root/deploy/craft/craft.sh" build $a test > "$dir/log/$a-test.log" 2>&1 && echo "ok    $a" || { echo "FAIL  $a: $dir/log/$a-test.log"; bad=1; }; done ;;
    *) one $x.py || bad=1 ;;
  esac
done; done
exit $bad
