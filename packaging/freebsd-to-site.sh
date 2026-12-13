#!/bin/bash
# The FreeBSD packages (maildot, osada-sync, osada desktop) into the site build-repo.sh made, as a
# signed pkg(8) repository: site/freebsd/<ABI>/ with its catalogue signed by an RSA key of its own
# (pkg does not take GPG), site/freebsd/osada.pub (that key's public half) and
# site/freebsd/osada.conf (the repository's file for /usr/local/etc/pkg/repos/). The catalogue
# is made by pkg repo on a FreeBSD machine (FREEBSD_SSH, a command that runs a command there);
# the key goes to it on stdin, into a 0600 file that is removed when pkg repo is done.
# The page and SHA256SUMS are made again.
#
#   OSADA_SIGN_KEY=<gpg fingerprint> FREEBSD_KEY=<the RSA key> FREEBSD_SSH=fbsd \
#     packaging/freebsd-to-site.sh <folder with the .pkg files> <out>
set -euo pipefail
SRC=$(cd "$(dirname "$0")/.." && pwd)
PKGS=$(realpath "${1:?the folder with the .pkg files}")
OUT=$(realpath "${2:?the out folder of build-repo.sh}")
KEY=${OSADA_SIGN_KEY:?the fingerprint of the signing key (for the page)}
RSA=${FREEBSD_KEY:?the RSA key that signs the pkg catalogue}
SSHC=${FREEBSD_SSH:?a command that runs a command on FreeBSD, e.g. fbsd}
ABI=${FREEBSD_ABI:-FreeBSD:15:amd64}
SITE=$OUT/site
SITE_URL=${OSADA_REPO_URL:-https://repo.th3rumbl3.com}
[ -f "$SITE/SHA256SUMS" ] || { echo "$SITE: no site (build-repo.sh first)" >&2; exit 1; }
ls "$PKGS"/*.pkg >/dev/null 2>&1 || { echo "no .pkg files in $PKGS" >&2; exit 1; }

R=$SITE/freebsd/$ABI
mkdir -p "$R/All"
cp "$PKGS"/*.pkg "$R/All/"
# only the newest of each package stays in the catalogue (pkg repo would list them all)
(cd "$R/All" && ls *.pkg | sed -E 's/-[^-]+\.pkg$//' | sort -u | while read -r n; do
    ls "$n"-[0-9]*.pkg | sort -V | head -n -1 | xargs -r rm -f
done)

echo "== the catalogue, on FreeBSD"
W=$($SSHC 'mktemp -d /tmp/osada-pkgrepo.XXXXXX')
trap '$SSHC "rm -rf $W" || true' EXIT
tar -C "$R" -cf - All | $SSHC "tar -C $W -xf -"
$SSHC "umask 077; cat > $W/key" < "$RSA"
$SSHC "set -e; cd $W; pkg repo -q . key; rm -f key; echo ABI:; for p in All/*.pkg; do pkg query -F \$p %q; done | sort -u"
$SSHC "cd $W && tar -cf - --exclude ./All ." | tar -C "$R" -xf -
ls "$R"

openssl rsa -in "$RSA" -pubout 2>/dev/null > "$SITE/freebsd/osada.pub"
cat > "$SITE/freebsd/osada.conf" <<EOR
osada: {
  url: "$SITE_URL/freebsd/\${ABI}",
  signature_type: "pubkey",
  pubkey: "/usr/local/etc/pkg/keys/osada.pub",
  enabled: yes
}
EOR

FPR=$(gpg --batch --with-colons --fingerprint "$KEY" | awk -F: '/^fpr/ {print $10; exit}' | sed 's/.\{4\}/& /g;s/ $//')
python3 -I "$SRC/packaging/repo-page.py" "$SITE" "$SITE_URL" "$FPR" > "$SITE/index.html.new"
mv "$SITE/index.html.new" "$SITE/index.html"
(cd "$SITE" && find . -type f ! -name SHA256SUMS ! -name index.html -printf '%P\n' | sort | xargs sha256sum > SHA256SUMS)
du -sh "$SITE/freebsd"; find "$SITE/freebsd" -name '*.pkg' -printf '%P %s\n' | sort
