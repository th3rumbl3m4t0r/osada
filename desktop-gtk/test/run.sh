#!/bin/bash
# osada desktop (GTK) end to end in a container: headless weston, a session bus, an osada drop-in,
# osada-sync, fake programs. run.sh <osada-desktop binary or RPM> <osada binary> <osada-sync rpm>
# IMAGE= (default localhost/osada-gtk-build:el10; with an RPM e.g. rockylinux/rockylinux:10, fedora:44:
# the RPM installed with what it needs, weston etc. added). X11=1: Xvfb and xdotool instead of weston (the
# right button pressed as a mouse does; Fedora's packages)
set -e
HERE=$(cd "$(dirname "$0")" && pwd)
BIN=$(realpath "$1"); OSADA=$(realpath "$2"); SYNC=$(realpath "$3")
case "$BIN" in *.rpm) M=/x/osada-desktop.rpm; R=1;; *) M=/x/osada-desktop; R=0;; esac
exec podman run --rm -e RPM=$R -e X11=${X11:-0} -v "$HERE":/t:ro,Z -v "$BIN":$M:ro,Z -v "$OSADA":/x/osada:ro,Z -v "$SYNC":/x/osada-sync.rpm:ro,Z \
  "${IMAGE:-localhost/osada-gtk-build:el10}" bash -c '
set -e
if [ "${RPM:-}" = 1 ]; then
  if [ -f /etc/rocky-release ]; then dnf -q -y install epel-release dnf-plugins-core >/dev/null 2>&1; dnf config-manager --set-enabled crb; fi
  dnf -q -y install /x/osada-desktop.rpm weston dbus-daemon python3 procps-ng mesa-dri-drivers >/tmp/dnf.log 2>&1 || { tail /tmp/dnf.log; exit 1; }
  rpm -q osada-desktop; APP=/usr/bin/osada-desktop
else APP=/x/osada-desktop; rpm -q gtk4 >/dev/null 2>&1 || dnf -q -y install gtk4 weston dbus-daemon python3 procps-ng mesa-dri-drivers shared-mime-info >/tmp/dnf.log 2>&1; fi
[ "$X11" = 1 ] && { dnf -q -y install xorg-x11-server-Xvfb xdotool >/tmp/dnfx.log 2>&1 || { tail /tmp/dnfx.log; exit 1; }; }
dnf -q -y install /x/osada-sync.rpm procps-ng >/dev/null 2>&1 || rpm -i --nodeps /x/osada-sync.rpm
D=/tmp/srv; mkdir -p $D/home
OSADA_DATA=$D/home OSADA_BIND=127.0.0.1:18983 OSADA_LINK_BIND=127.0.0.1:18984 OSADA_NODE=home /x/osada serve >$D/osada.log 2>&1 &
for i in $(seq 60); do [ -f $D/home/node/first-admin ] && break; sleep 1; done
sed -n "s/.*password: *//p" $D/home/node/first-admin > /tmp/apw
for i in $(seq 60); do curl -sf -o /dev/null http://127.0.0.1:18983/ && break; sleep 1; done
# the fake programs
mkdir -p ~/.local/share/applications ~/.config
install -m755 /t/fakeedit /usr/local/bin/fakeedit
printf "[Desktop Entry]\nType=Application\nName=Fake Editor\nExec=/usr/local/bin/fakeedit %%f\nMimeType=text/plain;\n" > ~/.local/share/applications/fakeedit.desktop
printf "[Default Applications]\ntext/plain=fakeedit.desktop\n" > ~/.config/mimeapps.list
mkdir -p /tmp/xdg; chmod 700 /tmp/xdg; export XDG_RUNTIME_DIR=/tmp/xdg
if [ "$X11" = 1 ]; then
  Xvfb :9 -screen 0 1400x900x24 >/tmp/xvfb.log 2>&1 &
  for i in $(seq 30); do [ -S /tmp/.X11-unix/X9 ] && break; sleep 0.5; done
  export DISPLAY=:9 GDK_BACKEND=x11
else
  weston --backend=headless --socket=wl-test >/tmp/weston.log 2>&1 &
  for i in $(seq 30); do [ -S /tmp/xdg/wl-test ] && break; sleep 0.5; done
  export WAYLAND_DISPLAY=wl-test GDK_BACKEND=wayland
fi
export GSK_RENDERER=cairo OSADA_DESKTOP_DEBUG=/tmp/dbg.sock APP
dbus-run-session -- bash -c "
  \$APP >/tmp/app.log 2>&1 &
  timeout 900 python3 -I /t/test_gtk.py http://127.0.0.1:18983 admin /tmp/apw; r=\$?
  sleep 1
  echo ---- app log; grep -v \"^$\" /tmp/app.log | tail -40
  exit \$r"
'
