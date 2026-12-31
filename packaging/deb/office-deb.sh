#!/bin/bash
# osada-office as a .deb (any Debian or Ubuntu: it is only files), out of the RPM craft.sh made, on
# a host with podman; packaging/extra-to-site.sh puts it in the apt pool.
#
#   packaging/deb/office-deb.sh <osada-office-*.noarch.rpm> <folder it goes to>
set -euo pipefail
R=$(realpath "${1:?the RPM}"); O=$(realpath "${2:?the folder}")
V=$(rpm -qp --nosignature --qf '%{version}-1' "$R")
W=$(mktemp -d "${TMPDIR:-/var/tmp}/osada-office-deb.XXXXXX"); trap 'rm -rf "$W"' EXIT
mkdir -p "$W/p/DEBIAN" && cd "$W/p"
rpm2cpio "$R" | cpio -idm --quiet --no-absolute-filenames
D=usr/share/doc/osada-office
mkdir -p "$D" && mv usr/share/licenses/osada-office/* "$D/" && rm -r usr/share/licenses
mv "$D/osada-LICENSE" "$D/copyright"
cat > DEBIAN/control <<EOC
Package: osada-office
Version: $V
Architecture: all
Maintainer: osada <packages@repo.th3rumbl3.com>
Installed-Size: $(du -sk usr | cut -f1)
Enhances: osada
Section: net
Priority: optional
Homepage: https://wiki.th3rumbl3.com/using/office
Description: osada's office in the browser: WordCraft, GridCraft and DeckCraft
 What osada serves its people's browsers for documents, spreadsheets and
 presentations in Word's, Excel's and PowerPoint's formats: ArtCraft's WordCraft,
 GridCraft and DeckCraft, compiled to WebAssembly, with osada's part built in.
 For the node that has the files. Without it these formats open in LibreOffice.
EOC
find . -type d -exec chmod 755 {} +
podman run --rm -v "$W:/w:Z" docker.io/library/debian:12 dpkg-deb --root-owner-group -Zxz -z1 -b /w/p "/w/osada-office_${V}_all.deb"
cp "$W/osada-office_${V}_all.deb" "$O/"
