#!/bin/sh
# osada desktop for FreeBSD (run on FreeBSD 15): the app (resources/app of the Linux build's
# osada-desktop-<v>-linux-x64.tar.gz: main.js, lib/, ui/, office/ with LibreOffice's files) on
# FreeBSD's own Electron (the electron42 package), as osada-desktop-<v>.pkg in OUT.
#
#   desktop/build-freebsd.sh osada-desktop-0.2.4-linux-x64.tar.gz OUT
set -eu
TGZ=$(realpath "$1")
mkdir -p "${2:-.}"
OUT=$(realpath "${2:-.}")
ELECTRON=${ELECTRON:-electron42}
command -v pkg >/dev/null || { echo "on FreeBSD" >&2; exit 1; }
pkg info -e "$ELECTRON" || { echo "pkg install $ELECTRON first" >&2; exit 1; }
W=$(mktemp -d /tmp/osada-desktop.XXXXXX)
trap 'rm -rf "$W"' EXIT
tar -C "$W" -xzf "$TGZ" osada-desktop/resources/app osada-desktop/LICENSE.osada osada-desktop/BUILD
VERSION=$(sed -n 's/.*"version": *"\([^"]*\)".*/\1/p' "$W/osada-desktop/resources/app/package.json" | head -1)
EV=$(pkg query %v "$ELECTRON")
S=$W/stage
P=$S/usr/local
mkdir -p "$P/share/osada-desktop" "$P/bin" "$P/share/applications" "$P/share/icons/hicolor/scalable/apps"
cp -R "$W/osada-desktop/resources/app" "$P/share/osada-desktop/app"
cp "$W/osada-desktop/LICENSE.osada" "$P/share/osada-desktop/"
echo "$(sed 's/^electron [^,]*/electron '"$EV"' (FreeBSD: '"$ELECTRON"')/' "$W/osada-desktop/BUILD")" > "$P/share/osada-desktop/BUILD"
cat > "$P/bin/osada-desktop" <<SH
#!/bin/sh
# osada desktop on FreeBSD's Electron ($ELECTRON)
exec /usr/local/bin/$ELECTRON /usr/local/share/osada-desktop/app "\$@"
SH
chmod 755 "$P/bin/osada-desktop"
cp "$P/share/osada-desktop/app/ui/osada.svg" "$P/share/icons/hicolor/scalable/apps/osada.svg"
cat > "$P/share/applications/osada-desktop.desktop" <<'D'
[Desktop Entry]
Type=Application
Name=osada
Comment=your osada: files, office, chat
Exec=osada-desktop %U
Icon=osada
Terminal=false
Categories=Network;Office;FileTransfer;
StartupWMClass=osada-desktop
D
cat > "$P/share/applications/osada-office.desktop" <<'D'
[Desktop Entry]
Type=Application
Name=osada office
Comment=documents, spreadsheets and presentations (LibreOffice in osada, with macros)
Exec=osada-desktop --office %F
Icon=osada
Terminal=false
Categories=Office;WordProcessor;Spreadsheet;Presentation;
MimeType=application/vnd.oasis.opendocument.text;application/vnd.oasis.opendocument.text-template;application/vnd.oasis.opendocument.spreadsheet;application/vnd.oasis.opendocument.spreadsheet-template;application/vnd.oasis.opendocument.presentation;application/vnd.oasis.opendocument.presentation-template;application/vnd.oasis.opendocument.graphics;application/vnd.openxmlformats-officedocument.wordprocessingml.document;application/vnd.openxmlformats-officedocument.wordprocessingml.template;application/vnd.ms-word.document.macroEnabled.12;application/msword;application/rtf;text/rtf;application/vnd.openxmlformats-officedocument.spreadsheetml.sheet;application/vnd.ms-excel.sheet.macroEnabled.12;application/vnd.ms-excel;application/vnd.openxmlformats-officedocument.presentationml.presentation;application/vnd.ms-powerpoint.presentation.macroEnabled.12;application/vnd.ms-powerpoint;text/csv;
StartupWMClass=osada-desktop
D
dep() { pkg query "  %n: { origin: %o, version: \"%v\" }" "$1"; }
cat > "$S/+MANIFEST" <<EOF
name: osada-desktop
version: "$VERSION"
origin: net/osada-desktop
comment: "osada on the desktop: its files in osada's office or your programs, locked while open"
www: "https://wiki.th3rumbl3.com/desktop/"
maintainer: "th3rumbl3m4t0r@users.noreply.github.com"
prefix: /usr/local
licenselogic: single
licenses: [AGPLv3]
categories: [net, editors]
desc: <<EOD
osada desktop is osada in a window of its own, together with osada's office (LibreOffice in
WebAssembly) for files on this computer. Files in osada open in place and are locked while a
program has them open. On FreeBSD it runs on the system's Electron ($ELECTRON).
EOD
deps: {
$(dep "$ELECTRON")
$(dep xdg-utils)
}
scripts: {
  post-install: "/usr/local/bin/update-desktop-database -q /usr/local/share/applications >/dev/null 2>&1 || true"
  post-deinstall: "/usr/local/bin/update-desktop-database -q /usr/local/share/applications >/dev/null 2>&1 || true"
}
EOF
(cd "$S" && find usr -type f -o -type l | sed 's#^usr/local/##' | sort) > "$W/plist"
mkdir -p "$OUT"
pkg create -M "$S/+MANIFEST" -p "$W/plist" -r "$S" -o "$OUT"
ls -la "$OUT/osada-desktop-$VERSION.pkg"
