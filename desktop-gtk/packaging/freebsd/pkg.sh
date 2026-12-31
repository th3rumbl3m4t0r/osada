#!/bin/sh
# The FreeBSD package (run on FreeBSD 15, from the app's folder): builds the release binary and
# makes osada-desktop-<version>.pkg in target/pkg/ with pkg-create(8). Build needs: pkg install
# rust pkgconf gtk4. The package depends on gtk4 (osada's office: the default browser).
set -eu
cd "$(dirname "$0")/../.."
VER=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-3} cargo build --release
STAGE=$(mktemp -d)
trap 'rm -rf "$STAGE"' EXIT
P=$STAGE/usr/local
install -d "$P/bin" "$P/share/applications" "$P/share/icons/hicolor/scalable/apps" "$P/share/metainfo" "$P/share/licenses/osada-desktop"
install -m 755 target/release/osada-desktop "$P/bin/osada-desktop"
install -m 644 packaging/io.github.th3rumbl3m4t0r.osada.desktop "$P/share/applications/"
install -m 644 packaging/io.github.th3rumbl3m4t0r.osada.svg "$P/share/icons/hicolor/scalable/apps/"
install -m 644 packaging/io.github.th3rumbl3m4t0r.osada.metainfo.xml "$P/share/metainfo/"
install -m 644 LICENSE "$P/share/licenses/osada-desktop/LICENSE"
dep() { pkg query "  %n: { origin: %o, version: \"%v\" }" "$1"; }
cat > "$STAGE/+MANIFEST" <<M
name: osada-desktop
version: "$VER"
origin: net/osada-desktop
comment: "osada desktop: your osada's files on this computer (GTK 4)"
www: "https://wiki.th3rumbl3.com/desktop/"
maintainer: "rumbling@example.org"
prefix: /usr/local
licenselogic: single
licenses: [AGPLv3]
categories: [net, deskutils]
desc: <<EOD
osada desktop shows your osada's places and folders. A file opens in a program of this computer:
locked in osada while it is open, each save going back up at once. Office files open in osada's
office in the default browser, with everyone in them at once. Synced folders
through osada-sync; mail and calendar are maildot's. No web engine of its own, no Electron.
EOD
deps: {
$(dep gtk4)
}
M
cat > "$STAGE/plist" <<M
bin/osada-desktop
share/applications/io.github.th3rumbl3m4t0r.osada.desktop
share/icons/hicolor/scalable/apps/io.github.th3rumbl3m4t0r.osada.svg
share/metainfo/io.github.th3rumbl3m4t0r.osada.metainfo.xml
share/licenses/osada-desktop/LICENSE
M
mkdir -p target/pkg
pkg create -M "$STAGE/+MANIFEST" -p "$STAGE/plist" -r "$STAGE" -o target/pkg
ls -la target/pkg/osada-desktop-"$VER".pkg
