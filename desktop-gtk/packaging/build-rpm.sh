#!/bin/bash
# Builds the release binary and the RPM (EL10 / Fedora, x86_64) into target/rpm/. Needs cargo,
# gtk4-devel and rpm-build. Run from anywhere.
set -euo pipefail
cd "$(dirname "$0")/.."
VER=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
cargo build --release
T=${CARGO_TARGET_DIR:-target}
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$WORK"/{SOURCES,SPECS,BUILD,RPMS,SRPMS,BUILDROOT} "$WORK/osada-desktop-$VER"
cp "$T/release/osada-desktop" LICENSE packaging/io.github.th3rumbl3m4t0r.osada.{desktop,svg,metainfo.xml} "$WORK/osada-desktop-$VER/"
tar -C "$WORK" -czf "$WORK/SOURCES/osada-desktop-$VER.tar.gz" "osada-desktop-$VER"
rpmbuild -bb --define "_topdir $WORK" --define "ver $VER" packaging/osada-desktop.spec
mkdir -p target/rpm
install -m 644 "$WORK"/RPMS/x86_64/osada-desktop-"$VER"-*.rpm target/rpm/
ls -l target/rpm/osada-desktop-"$VER"-*.rpm
