#!/bin/bash
# osada desktop's test of its server window (Round 28) in a Rocky Linux 9 container (Xvfb): the RPM,
# an osada drop-in in the same container with the office site (the engine's files and osada's page),
# the app set to it; desktop/test_server.js signs in, edits a file in the office, sees it saved.
#   desktop/test-server.sh <the RPM> <osada binary> <the engine's folder (soffice.*)> <web/zetaoffice>
set -euo pipefail
RPM=$(realpath "$1"); BIN=$(realpath "$2"); ENGINE=$(realpath "$3"); PAGE=$(realpath "$4"); HERE=$(cd "$(dirname "$0")" && pwd)
podman run --rm -e RPM_NAME="$(basename "$RPM")" -v "$(dirname "$RPM"):/rpm:ro,Z" -v "$HERE:/t:ro,Z" \
	-v "$BIN:/x/osada:ro,Z" -v "$ENGINE:/engine:ro,Z" -v "$PAGE:/page:ro,Z" docker.io/rockylinux/rockylinux:9 bash -c '
set -e
dnf -q -y install epel-release >/dev/null 2>&1 || true
dnf -q -y module enable nodejs:22 >/dev/null 2>&1 || true
dnf -q -y install "/rpm/$RPM_NAME" xorg-x11-server-Xvfb nodejs python3 >/dev/null 2>&1
D=/tmp/srv; mkdir -p $D/home
OSADA_DATA=$D/home OSADA_BIND=127.0.0.1:18983 OSADA_LINK_BIND=127.0.0.1:18984 OSADA_NODE=home /x/osada serve >$D/osada.log 2>&1 &
for i in $(seq 60); do [ -f $D/home/node/first-admin ] && break; sleep 1; done
PW=$(sed -n "s/.*password: *//p" $D/home/node/first-admin)
mkdir -p $D/home/node/web/zetaoffice
cp /engine/soffice.* /page/* $D/home/node/web/zetaoffice/
for n in osada osada-desktop; do mkdir -p ~/.config/$n; echo "{\"server\": \"http://127.0.0.1:18983\", \"recent\": []}" > ~/.config/$n/config.json; done
python3 - <<"PY"
import zipfile
z = zipfile.ZipFile("/tmp/srv.odt", "w")
z.writestr(zipfile.ZipInfo("mimetype"), "application/vnd.oasis.opendocument.text")
z.writestr("META-INF/manifest.xml", "<?xml version=\"1.0\" encoding=\"UTF-8\"?><manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.2\"><manifest:file-entry manifest:full-path=\"/\" manifest:media-type=\"application/vnd.oasis.opendocument.text\"/><manifest:file-entry manifest:full-path=\"content.xml\" manifest:media-type=\"text/xml\"/></manifest:manifest>")
z.writestr("content.xml", "<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document-content xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" office:version=\"1.2\"><office:body><office:text><text:p>head</text:p><text:p>tail</text:p></office:text></office:body></office:document-content>")
z.close()
PY
Xvfb :99 -screen 0 1400x900x24 >/dev/null 2>&1 &
export DISPLAY=:99
osada-desktop --no-sandbox --remote-debugging-port=9222 --remote-allow-origins=* >/tmp/app.log 2>&1 &
set +e
node /t/test_server.js http://127.0.0.1:18983 admin "$PW" /tmp/srv.odt
R=$?
[ $R = 0 ] || { grep -v dbus /tmp/app.log | tail -12; tail -5 $D/osada.log; }
exit $R
'
