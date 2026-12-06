#!/bin/bash
# osada desktop (Round 28; Round 40: lib/, the app's windows): Electron with the app (desktop/), the office page (web/zetaoffice/) and
# LibreOffice's files (ENGINE: a folder with soffice.js, .wasm, .data, .data.js.metadata), then an
# RPM for Rocky 9 and one for Rocky 10 (rpmbuild in their containers, podman).
#
#   ENGINE=/data/lowasm/engine desktop/build.sh OUT
set -euo pipefail
HERE=$(cd "$(dirname "$0")/.." && pwd)
OUT=$(realpath -m "${1:?the folder for the packages}")
ENGINE=${ENGINE:?a folder with LibreOffice\'s soffice.* files}
ELECTRON=${ELECTRON:-45.5.0}
VERSION=$(python3 -c "import json; print(json.load(open('$HERE/desktop/package.json'))['version'])")
CACHE=${CACHE:-$HOME/.cache/osada-desktop}
mkdir -p "$CACHE" "$OUT"
Z=$CACHE/electron-v$ELECTRON-linux-x64.zip
if [ ! -f "$Z" ]; then
  curl -fsSL -o "$Z.part" "https://github.com/electron/electron/releases/download/v$ELECTRON/electron-v$ELECTRON-linux-x64.zip"
  mv -f "$Z.part" "$Z"
fi
W=$(mktemp -d "${TMPDIR:-/var/tmp}/osada-desktop.XXXXXX"); trap 'rm -rf "$W"' EXIT
D=$W/osada-desktop
mkdir -p "$D" && (cd "$D" && unzip -q "$Z")
mv "$D/electron" "$D/osada-desktop"
rm -f "$D/resources/default_app.asar"
A=$D/resources/app
mkdir -p "$A/ui/static" "$A/office/static"
cp "$HERE"/desktop/{main.js,preload-office.js,preload-start.js,preload-server.js,preload-app.js,package.json} "$A/"
mkdir -p "$A/lib"
cp "$HERE"/desktop/lib/*.js "$A/lib/"
cp "$HERE"/desktop/ui/{start.html,start.js,files.html,files.js,settings.html,settings.js,openwith.html,openwith.js,app.css} "$A/ui/"
cp "$HERE"/static1/favicon.svg "$A/ui/osada.svg"
for d in ui office; do cp "$HERE"/static/{x11.css,x11.js} "$HERE"/static1/favicon.svg "$A/$d/static/"; done
cp "$HERE"/web/zetaoffice/{index.html,office.js,office_thread.js,office_merge.js,office_comments.js,office_look.js,zeta.js,zetajs-LICENSE} "$A/office/"
cp "$ENGINE"/soffice.js "$ENGINE"/soffice.wasm "$ENGINE"/soffice.data "$ENGINE"/soffice.data.js.metadata "$A/office/"
[ -f "$ENGINE/soffice.worker.js" ] && cp "$ENGINE/soffice.worker.js" "$A/office/" || true
cp "$HERE"/LICENSE "$D/LICENSE.osada"
echo "electron $ELECTRON, osada desktop $VERSION, engine $(sha256sum "$ENGINE/soffice.wasm" | cut -c1-16)" > "$D/BUILD"
tar -C "$W" -czf "$OUT/osada-desktop-$VERSION-linux-x64.tar.gz" osada-desktop
for el in 9 10; do
  podman run --rm -v "$W:/w:Z" -v "$HERE/desktop:/s:ro,Z" -v "$OUT:/out:Z" docker.io/rockylinux/rockylinux:$el bash -c "
    dnf -q -y install rpm-build >/dev/null 2>&1 &&
    rpmbuild -bb --define '_osada_dir /w/osada-desktop' --define '_osada_version $VERSION' --define '_topdir /w/rpm$el' /s/osada-desktop.spec >/w/rpm$el.log 2>&1 &&
    cp /w/rpm$el/RPMS/x86_64/*.rpm /out/" || { tail -20 "$W/rpm$el.log" >&2; exit 1; }
done
ls -la "$OUT"
