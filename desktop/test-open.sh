#!/bin/bash
# osada desktop 0.2.0's test (Round 40) in a Rocky Linux 9 container (Xvfb): the RPM, an osada drop-in
# in the same container with the office site, a stand-in program for text files (fake-edit: it holds
# the file open, writes to it, ends when /tmp/fake-exit is there); desktop/test_open.js drives it.
#   [OVERLAY=1] desktop/test-open.sh <the RPM> <osada binary> <the engine's folder (soffice.*)> <web/zetaoffice>
#   OVERLAY=1: this folder's main.js, preloads, lib/ and ui/ over the installed app's (a quick try)
set -euo pipefail
RPM=$(realpath "$1"); BIN=$(realpath "$2"); ENGINE=$(realpath "$3"); PAGE=$(realpath "$4"); HERE=$(cd "$(dirname "$0")" && pwd)
podman run --rm -e RPM_NAME="$(basename "$RPM")" -e OVERLAY="${OVERLAY:-}" -v "$(dirname "$RPM"):/rpm:ro,Z" -v "$HERE:/t:ro,Z" \
	-v "$BIN:/x/osada:ro,Z" -v "$ENGINE:/engine:ro,Z" -v "$PAGE:/page:ro,Z" docker.io/rockylinux/rockylinux:9 bash -c '
set -e
dnf -q -y install epel-release >/dev/null 2>&1 || true
dnf -q -y module enable nodejs:22 >/dev/null 2>&1 || true
dnf -q -y install "/rpm/$RPM_NAME" xorg-x11-server-Xvfb nodejs python3 gvfs dbus-daemon >/dev/null 2>&1
if [ -n "$OVERLAY" ]; then
	A=/opt/osada-desktop/resources/app
	cp /t/main.js /t/preload-*.js "$A/"; cp /t/lib/*.js "$A/lib/"; cp /t/ui/*.html /t/ui/*.js /t/ui/*.css "$A/ui/"
	echo "overlay: this folder over the installed app"
fi
D=/tmp/srv; mkdir -p $D/home
OSADA_DATA=$D/home OSADA_BIND=127.0.0.1:18983 OSADA_LINK_BIND=127.0.0.1:18984 OSADA_NODE=home /x/osada serve >$D/osada.log 2>&1 &
for i in $(seq 60); do [ -f $D/home/node/first-admin ] && break; sleep 1; done
PW=$(sed -n "s/.*password: *//p" $D/home/node/first-admin)
W=$D/home/node/web/zetaoffice
mkdir -p $W
cp /engine/soffice.* /page/* $W/
(cd $W && sha256sum soffice.js soffice.wasm soffice.data soffice.data.js.metadata > SHA256SUMS)
# the stand-in program, the type of choice for .txt (and .odt in osada) set before the start
cat > /usr/local/bin/fake-edit <<"PY"
#!/usr/bin/python3
import os, sys, time
f = sys.argv[1]
def say(s):
    with open("/tmp/fake.log", "a") as l: l.write(s + "\n")
say("opened " + f)
h = open(f, "r+")
time.sleep(2)
data = h.read()
h.seek(0); h.write(data + "from the fake editor\n"); h.truncate(); h.flush()
say("saved " + f)
while not os.path.exists("/tmp/fake-exit"): time.sleep(0.3)
h.close()
say("exit " + f)
PY
chmod 755 /usr/local/bin/fake-edit
# (Round 46) a stand-in WordCraft (ArtCraft): its control channel as its docs/control-protocol.md
# says (127.0.0.1, JSON lines, the token first), the documents it has (ui.inspect), file.autosave
cat > /usr/local/bin/wordcraft <<"PY"
#!/usr/bin/python3
import json, os, socket, sys, time
f = os.path.abspath(sys.argv[-1])
def say(s):
    with open("/tmp/wc.log", "a") as l: l.write(s + "\n")
port, token = os.environ.get("WORDCRAFT_CONTROL_PORT"), os.environ.get("WORDCRAFT_CONTROL_TOKEN")
say("opened %s control=%s token=%s" % (f, port or "-", "yes" if token else "-"))
h = open(f, "rb")
if port:
    time.sleep(1.5)
    s = socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s.bind(("127.0.0.1", int(port))); s.listen(4); s.settimeout(0.3)
    while not os.path.exists("/tmp/fake-exit"):
        try: c, _ = s.accept()
        except socket.timeout: continue
        c.settimeout(30); r = c.makefile("r"); w = c.makefile("w"); authed = False
        try:
            for line in r:
                m = json.loads(line); mid = m.get("id"); meth = m.get("method"); p = m.get("params") or {}
                if not authed:
                    authed = meth == "auth" and p.get("token") == token
                    out = {"id": mid, "ok": True, "result": {"authenticated": True}} if authed else {"id": mid, "ok": False, "error": "not authenticated"}
                elif meth == "ui.inspect":
                    out = {"id": mid, "ok": True, "result": {"document": 3, "documents": [{"id": 3, "title": os.path.basename(f), "path": f, "dirty": False, "active": True}]}}
                elif meth == "engine.execute" and p.get("command") == "file.autosave":
                    say("autosave %s doc %s value %s" % (f, p.get("doc"), (p.get("params") or {}).get("value")))
                    out = {"id": mid, "ok": True, "result": {"value": True}}
                else:
                    out = {"id": mid, "ok": False, "error": "unknown method"}
                w.write(json.dumps(out) + "\n"); w.flush()
                if not authed: break
        except (OSError, ValueError): pass
        c.close()
else:
    while not os.path.exists("/tmp/fake-exit"): time.sleep(0.3)
h.close()
say("exit " + f)
PY
chmod 755 /usr/local/bin/wordcraft
mkdir -p ~/.local/share/applications
printf "[Desktop Entry]\nType=Application\nName=WordCraft\nExec=wordcraft %%F\nMimeType=application/vnd.openxmlformats-officedocument.wordprocessingml.document;\n" > ~/.local/share/applications/ai.storyteller.wordcraft.desktop
printf "[Desktop Entry]\nType=Application\nName=Fake editor\nExec=/usr/local/bin/fake-edit %%f\nMimeType=text/plain;\n" > ~/.local/share/applications/fake-edit.desktop
mkdir -p ~/.config/osada
echo "{\"server\": \"http://127.0.0.1:18983\", \"recent\": [], \"open\": {\"types\": {\"txt\": {\"how\": \"program\", \"app\": \"fake-edit.desktop\", \"appName\": \"Fake editor\"}, \"odt\": {\"how\": \"osada\"}}, \"files\": {}}}" > ~/.config/osada/config.json
python3 - <<"PY"
import zipfile
z = zipfile.ZipFile("/tmp/doc.odt", "w")
z.writestr(zipfile.ZipInfo("mimetype"), "application/vnd.oasis.opendocument.text")
z.writestr("META-INF/manifest.xml", "<?xml version=\"1.0\" encoding=\"UTF-8\"?><manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.2\"><manifest:file-entry manifest:full-path=\"/\" manifest:media-type=\"application/vnd.oasis.opendocument.text\"/><manifest:file-entry manifest:full-path=\"content.xml\" manifest:media-type=\"text/xml\"/></manifest:manifest>")
z.writestr("content.xml", "<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document-content xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" office:version=\"1.2\"><office:body><office:text><text:p>head</text:p><text:p>tail</text:p></office:text></office:body></office:document-content>")
z.close()
PY
Xvfb :99 -screen 0 1400x900x24 >/dev/null 2>&1 &
# a session bus, for GIO (osada in Files)
export XDG_RUNTIME_DIR=/tmp/xdg; mkdir -p -m 700 $XDG_RUNTIME_DIR
export DBUS_SESSION_BUS_ADDRESS=$(dbus-daemon --session --fork --print-address=1)
export DISPLAY=:99 OSADA_DESKTOP_TEST=1 OSADA_TEST_ANSWERS=/tmp/answers OSADA_TEST_MENU=/tmp/menu
: > /tmp/answers; : > /tmp/menu
osada-desktop --no-sandbox --remote-debugging-port=9222 --remote-allow-origins=* >/tmp/app.log 2>&1 &
set +e
node /t/test_open.js http://127.0.0.1:18983 admin "$PW" /tmp/doc.odt
R=$?
echo "--- the app said"; grep -v -i "dbus\|gles\|viz\|gpu" /tmp/app.log | tail -25
echo "--- the program said"; cat /tmp/fake.log 2>/dev/null; echo "--- WordCraft (the stand-in) said"; cat /tmp/wc.log 2>/dev/null
[ $R = 0 ] || tail -8 $D/osada.log
exit $R
'
