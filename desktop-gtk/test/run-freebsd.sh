#!/bin/bash
# osada desktop (GTK) end to end on the FreeBSD 15 VM (fbsd; ssh 127.0.0.1:2222), as tester, with
# Xvfb: an osada drop-in here (127.0.0.1:18993, in the VM the same through ssh -R: osada-sync
# takes http only to this computer), the package
# installed there. run-freebsd.sh <osada-desktop .pkg in the VM> <osada binary here>
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
PKG=$1; OSADA=$(realpath "$2")
D=$(mktemp -d /var/tmp/odg-fbsd.XXXX); mkdir -p $D/home
OSADA_DATA=$D/home OSADA_BIND=127.0.0.1:18993 OSADA_LINK_BIND=127.0.0.1:18994 OSADA_NODE=home setsid "$OSADA" serve >$D/osada.log 2>&1 &
SRV=$!
ssh -q -N -i /data/vm/freebsd/vmkey -p 2222 -o BatchMode=yes -o ExitOnForwardFailure=yes -R 18993:127.0.0.1:18993 root@127.0.0.1 &
TUN=$!
trap 'kill $SRV $TUN 2>/dev/null; sleep 1; rm -rf "$D"' EXIT
for i in $(seq 60); do [ -f $D/home/node/first-admin ] && break; sleep 1; done
sed -n "s/.*password: *//p" $D/home/node/first-admin > $D/apw
for i in $(seq 60); do curl -sf -o /dev/null http://127.0.0.1:18993/ && break; sleep 1; done
scp -q -i /data/vm/freebsd/vmkey -P 2222 -o BatchMode=yes "$HERE"/test_gtk.py "$HERE"/fakeedit "$HERE"/fakebrowser $D/apw root@127.0.0.1:/tmp/ || exit 1
fbsd "set -e
pkg add -f $PKG >/dev/null 2>&1 || pkg install -y $PKG >/dev/null
pkg info osada-desktop | head -2
rm -rf /t; mkdir -p /t; mv /tmp/test_gtk.py /tmp/fakeedit /tmp/fakebrowser /t/; chmod 755 /t/*; install -m 755 /t/fakeedit /usr/local/bin/fakeedit
install -o tester -m 600 /tmp/apw /home/tester/apw; rm /tmp/apw
pkill -u tester -f osada-desktop || true; pkill -u tester osada-sync || true
su -l tester -c 'rm -rf ~/.config/osada-desktop ~/.config/osada-sync ~/.local/share/osada-desktop ~/SyncHere /tmp/fe-* /tmp/browser.log /tmp/dbg-t.sock
mkdir -p ~/.local/share/applications ~/.config
printf \"[Desktop Entry]\nType=Application\nName=Fake Editor\nExec=/usr/local/bin/fakeedit %%f\nMimeType=text/plain;\n\" > ~/.local/share/applications/fakeedit.desktop
printf \"[Default Applications]\ntext/plain=fakeedit.desktop\n\" > ~/.config/mimeapps.list
Xvfb :9 -screen 0 1280x800x24 >/tmp/xvfb-t.log 2>&1 &
X=\$!; sleep 2
export DISPLAY=:9 GDK_BACKEND=x11 GSK_RENDERER=cairo OSADA_DESKTOP_DEBUG=/tmp/dbg-t.sock
dbus-run-session -- sh -c \"osada-desktop >/tmp/app-t.log 2>&1 & timeout 900 python3 -I /t/test_gtk.py http://127.0.0.1:18993 admin ~/apw; r=\\\$?; sleep 1; echo ---- app log; grep \\\"osada desktop\\\" /tmp/app-t.log | tail -20; exit \\\$r\"
r=\$?; kill \$X; exit \$r'"
