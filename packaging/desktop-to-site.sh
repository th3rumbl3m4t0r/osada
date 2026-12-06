#!/bin/bash
# osada desktop's packages alone into the site build-repo.sh made (Round 42): its RPMs signed and
# put in the EL9 and EL10 repositories (their metadata made again and signed), the .repo files as
# build-repo.sh writes them, the page and SHA256SUMS made again. osada's own packages are not
# built again (the same version built twice would be other bytes under the same name).
#
#   OSADA_SIGN_KEY=<fingerprint> GNUPGHOME=<its keyring> packaging/desktop-to-site.sh <folder with desktop/build.sh's RPMs> <out>
set -euo pipefail
SRC=$(cd "$(dirname "$0")/.." && pwd)
DESK=$(realpath "${1:?the folder with osada-desktop-*.el9 and .el10 RPMs}")
OUT=$(realpath "${2:?the out folder of build-repo.sh}")
KEY=${OSADA_SIGN_KEY:?the fingerprint of the signing key}
SITE=$OUT/site
SITE_URL=${OSADA_REPO_URL:-https://repo.th3rumbl3.com}
[ -f "$SITE/SHA256SUMS" ] || { echo "$SITE: no site (build-repo.sh first)" >&2; exit 1; }
W=$(mktemp -d "${TMPDIR:-/var/tmp}/osada-desktop-site.XXXXXX"); trap 'rm -rf "$W"' EXIT

echo "== signed"
for el in el9 el10; do
    d=$(ls "$DESK"/osada-desktop-*."$el".x86_64.rpm 2>/dev/null | sort -V | tail -1)
    [ -s "$d" ] || { echo "no osada-desktop RPM for $el in $DESK" >&2; exit 1; }
    mkdir -p "$W/$el" && cp "$d" "$W/$el/"
done
rpmsign --define "_gpg_name $KEY" --define "_gpg_digest_algo sha256" --addsign "$W"/el9/*.rpm "$W"/el10/*.rpm >/dev/null
for r in "$W"/el9/*.rpm "$W"/el10/*.rpm; do rpm -Kv --nosignature "$r" >/dev/null; done

echo "== the site"
for el in el9 el10; do
    R=$SITE/$el/x86_64
    cp "$W/$el"/*.rpm "$R/"
    createrepo_c -q --update "$R"
    rm -f "$R/repodata/repomd.xml.asc"
    gpg --batch --yes -u "$KEY" --detach-sign --armor "$R/repodata/repomd.xml"
done
# the .repo files as build-repo.sh now writes them (metadata_expire: new packages seen within the hour)
for f in osada.repo osada-fedora.repo; do
    grep -q '^metadata_expire=' "$SITE/$f" || sed -i '/^gpgkey=/a metadata_expire=1h' "$SITE/$f"
done
FPR=$(gpg --batch --with-colons --fingerprint "$KEY" | awk -F: '/^fpr/ {print $10; exit}' | sed 's/.\{4\}/& /g;s/ $//')
python3 -I "$SRC/packaging/repo-page.py" "$SITE" "$SITE_URL" "$FPR" > "$SITE/index.html.new"
mv "$SITE/index.html.new" "$SITE/index.html"
(cd "$SITE" && find . -type f ! -name SHA256SUMS ! -name index.html -printf '%P\n' | sort | xargs sha256sum > SHA256SUMS)
find "$SITE" -name 'osada-desktop-*.rpm' -printf '%P %s\n' | sort
