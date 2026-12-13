#!/bin/bash
# Packages built apart from osada (osada-sync: one RPM for every EL and Fedora, one .deb; maildot:
# an RPM for each system) into the site build-repo.sh made: the RPMs signed and put in the dnf
# repositories there (one with a dist tag, .el10. / .el9. / .fc44., only in its own: el10, el9,
# fedora/44; one without, in every one; their metadata made again and signed), the .debs in the apt pool (Packages and Release made again and signed),
# the page and SHA256SUMS made again. Nothing of osada's own is built again.
#
#   OSADA_SIGN_KEY=<fingerprint> GNUPGHOME=<its keyring> packaging/extra-to-site.sh <folder with *.rpm and *.deb> <out>
set -euo pipefail
SRC=$(cd "$(dirname "$0")/.." && pwd)
IN=$(realpath "${1:?the folder with the RPMs and .debs}")
OUT=$(realpath "${2:?the out folder of build-repo.sh}")
KEY=${OSADA_SIGN_KEY:?the fingerprint of the signing key}
SITE=$OUT/site
SITE_URL=${OSADA_REPO_URL:-https://repo.th3rumbl3.com}
IMGDEB=docker.io/library/debian:12
[ -f "$SITE/SHA256SUMS" ] || { echo "$SITE: no site (build-repo.sh first)" >&2; exit 1; }
W=$(mktemp -d "${TMPDIR:-/var/tmp}/osada-extra-site.XXXXXX"); trap 'rm -rf "$W"' EXIT

shopt -s nullglob
RPMS=("$IN"/*.rpm); DEBS=("$IN"/*.deb)
[ ${#RPMS[@]} -gt 0 ] || [ ${#DEBS[@]} -gt 0 ] || { echo "no RPMs or .debs in $IN" >&2; exit 1; }

if [ ${#RPMS[@]} -gt 0 ]; then
    echo "== signed"
    cp "${RPMS[@]}" "$W/"
    rpmsign --define "_gpg_name $KEY" --define "_gpg_digest_algo sha256" --addsign "$W"/*.rpm >/dev/null
    for r in "$W"/*.rpm; do rpm -Kv --nosignature "$r" >/dev/null; done
    echo "== the dnf repositories"
    for md in "$SITE"/el*/x86_64/repodata "$SITE"/fedora/*/x86_64/repodata; do
        R=$(dirname "$md")
        rel=${R#$SITE/}
        case $rel in el*) dist=${rel%%/*} ;; fedora/*) dist=fc$(echo "$rel" | cut -d/ -f2) ;; *) dist=none ;; esac
        n=0
        for r in "$W"/*.rpm; do
            tag=$(basename "$r" | sed -n 's/.*\.\(el[0-9]\+\|fc[0-9]\+\)\(_[0-9.]\+\)\?\.[a-z0-9_]\+\.rpm$/\1/p')
            if [ -z "$tag" ] || [ "$tag" = "$dist" ]; then cp "$r" "$R/"; n=$((n + 1)); fi
        done
        [ $n -gt 0 ] || continue
        createrepo_c -q --update "$R"
        rm -f "$R/repodata/repomd.xml.asc"
        gpg --batch --yes -u "$KEY" --detach-sign --armor "$R/repodata/repomd.xml"
        echo "   $rel: $n"
    done
fi

if [ ${#DEBS[@]} -gt 0 ]; then
    echo "== the apt repository"
    D=$SITE/deb
    for d in "${DEBS[@]}"; do
        n=$(basename "$d" | cut -d_ -f1)
        mkdir -p "$D/pool/main/${n:0:1}/$n" && cp "$d" "$D/pool/main/${n:0:1}/$n/"
    done
    rm -f "$D/dists/stable/Release" "$D/dists/stable/InRelease" "$D/dists/stable/Release.gpg"
    podman run --rm -v "$D:/repo:Z" "$IMGDEB" bash -euc '
        apt-get -qq update && apt-get -qq install -y apt-utils xz-utils >/dev/null
        cd /repo
        mkdir -p dists/stable/main/binary-amd64
        apt-ftparchive packages pool > dists/stable/main/binary-amd64/Packages
        gzip -9nkf dists/stable/main/binary-amd64/Packages
        xz -kf dists/stable/main/binary-amd64/Packages
        apt-ftparchive -o APT::FTPArchive::Release::Origin=osada -o APT::FTPArchive::Release::Label=osada \
            -o APT::FTPArchive::Release::Suite=stable -o APT::FTPArchive::Release::Codename=stable \
            -o APT::FTPArchive::Release::Architectures=amd64 -o APT::FTPArchive::Release::Components=main \
            -o "APT::FTPArchive::Release::Description=osada for Debian and Ubuntu" \
            release dists/stable > /tmp/Release
        mv /tmp/Release dists/stable/Release'
    gpg --batch --yes -u "$KEY" --digest-algo SHA512 --clearsign -o "$D/dists/stable/InRelease" "$D/dists/stable/Release"
    gpg --batch --yes -u "$KEY" --digest-algo SHA512 --detach-sign --armor -o "$D/dists/stable/Release.gpg" "$D/dists/stable/Release"
fi

FPR=$(gpg --batch --with-colons --fingerprint "$KEY" | awk -F: '/^fpr/ {print $10; exit}' | sed 's/.\{4\}/& /g;s/ $//')
python3 -I "$SRC/packaging/repo-page.py" "$SITE" "$SITE_URL" "$FPR" > "$SITE/index.html.new"
mv "$SITE/index.html.new" "$SITE/index.html"
(cd "$SITE" && find . -type f ! -name SHA256SUMS ! -name index.html -printf '%P\n' | sort | xargs sha256sum > SHA256SUMS)
for r in "${RPMS[@]}" "${DEBS[@]}"; do n=$(basename "$r"); find "$SITE" -name "$n" -printf '%P %s\n'; done | sort
