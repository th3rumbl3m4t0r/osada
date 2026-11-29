#!/bin/bash
# inside the test's container (test-desktop.sh): EL (9|10), RPM_NAME (in /rpm), this folder in /t
set -e
dnf -q -y install epel-release >/dev/null 2>&1 || true
if [ "$EL" = 9 ]; then
	dnf -q -y module enable nodejs:22 >/dev/null 2>&1 || true
	SHOW=xorg-x11-server-Xvfb
else
	SHOW=weston
fi
dnf -q -y --enablerepo=crb install "/rpm/$RPM_NAME" $SHOW nodejs python3 >/dev/null 2>&1 ||
	dnf -y --enablerepo=crb install "/rpm/$RPM_NAME" $SHOW nodejs python3 2>&1 | tail -5
node --version
rpm -q osada-desktop
if [ "$EL" = 9 ]; then
	Xvfb :99 -screen 0 1400x900x24 >/dev/null 2>&1 &
	export DISPLAY=:99
	ON=()
else
	export XDG_RUNTIME_DIR=/tmp/xdg
	mkdir -p -m 700 "$XDG_RUNTIME_DIR"
	weston --backend=headless --socket=wl-test --width=1400 --height=900 >/tmp/weston.log 2>&1 &
	for i in $(seq 20); do [ -S "$XDG_RUNTIME_DIR/wl-test" ] && break; sleep 0.5; done
	export WAYLAND_DISPLAY=wl-test
	ON=(--ozone-platform=wayland)
fi
export OSADA_DESKTOP_TEST=1
mkdir -p /tmp/t && cd /tmp/t
python3 - <<'PY'
import zipfile
z = zipfile.ZipFile('/tmp/t/local.odt', 'w')
z.writestr(zipfile.ZipInfo('mimetype'), 'application/vnd.oasis.opendocument.text')
z.writestr('META-INF/manifest.xml', '<?xml version="1.0" encoding="UTF-8"?><manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.2"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.text"/><manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/></manifest:manifest>')
z.writestr('content.xml', '<?xml version="1.0" encoding="UTF-8"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.2"><office:body><office:text><text:p>head</text:p><text:p>middle</text:p><text:p>tail</text:p></office:text></office:body></office:document-content>')
z.close()
PY
osada-desktop --no-sandbox "${ON[@]}" --remote-debugging-port=9222 --remote-allow-origins=* /tmp/t/local.odt >/tmp/app.log 2>&1 &
set +e
node /t/test_desktop.js /tmp/t/local.odt head
R=$?
[ $R = 0 ] || grep -v dbus /tmp/app.log | tail -20
exit $R
