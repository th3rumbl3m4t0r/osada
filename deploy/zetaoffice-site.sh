#!/bin/sh
# The office suite's site (Round 18): ZetaOffice's files (LibreOffice compiled to WebAssembly, as
# its CDN serves them: soffice.wasm and soffice.data brotli only) with plain and gzip copies next
# to them, and osada's page (web/zetaoffice/: index.html, office.js, office_thread.js,
# office_merge.js, zeta.js).
#
#   deploy/zetaoffice-site.sh <the site's folder> [owner]
#   e.g. deploy/zetaoffice-site.sh /home/osada/node/web/zetaoffice osada
#
# Then the site in node control (admin → web → add a site, or `osada web import`):
#   {"zetaoffice": {"title": "office (LibreOffice in the browser)", "node": "<the node>",
#    "site": {"names": [], "under_web": true, "office": true, "content": {"kind": "static"},
#             "headers": {"Cross-Origin-Opener-Policy": "same-origin",
#                         "Cross-Origin-Embedder-Policy": "require-corp"}}}}
# Needs curl, brotli and gzip. ZETA_BASE: another place to take the files from (served as the
# CDN does). ZETA_DIR: a folder with the files instead (osada's own build with Basic and VBA,
# deploy/office-engine/: plain or .br). PAGE_ONLY=1: only osada's page (the engine as it is).
# MODE: the files' mode (default 0644; home's site keeps 0640).
set -eu
to=${1:?the site folder}
owner=${2:-}
here=$(cd "$(dirname "$0")/.." && pwd)
base=${ZETA_BASE:-https://cdn.zetaoffice.net/zetaoffice_latest}
tmp=$(mktemp -d "${TMPDIR:-/var/tmp}/zetaoffice.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
cd "$tmp"
if [ "${PAGE_ONLY:-}" != 1 ]; then
	for f in soffice.js soffice.wasm soffice.data; do
		if [ -n "${ZETA_DIR:-}" ]; then
			if [ -f "$ZETA_DIR/$f" ]; then
				cp "$ZETA_DIR/$f" "$f"
				brotli -q 11 -w 24 -c "$f" > "$f.br"
			else
				cp "$ZETA_DIR/$f.br" "$f.br"
				brotli -d -c "$f.br" > "$f"
			fi
		else
			curl -sS --fail --max-time 900 -H 'accept-encoding: br' -o "$f.br" "$base/$f"
			brotli -d -c "$f.br" > "$f"
		fi
		brotli -t "$f.br"
		gzip -9 -k -n "$f"
	done
	if [ -n "${ZETA_DIR:-}" ]; then
		cp "$ZETA_DIR/soffice.data.js.metadata" .
	else
		curl -sS --fail --max-time 120 -o soffice.data.js.metadata "$base/soffice.data.js.metadata"
	fi
	head -c 4 soffice.wasm | od -A n -t x1 | grep -q '00 61 73 6d' || { echo "soffice.wasm is not WebAssembly" >&2; exit 1; }
	sha256sum soffice.* > SHA256SUMS
fi
cp "$here"/web/zetaoffice/index.html "$here"/web/zetaoffice/office.js "$here"/web/zetaoffice/office_thread.js \
	"$here"/web/zetaoffice/office_merge.js "$here"/web/zetaoffice/zeta.js "$here"/web/zetaoffice/zetajs-LICENSE \
	"$here"/web/zetaoffice/README.md .
mkdir -p "$to"
for f in *; do
	install -m "${MODE:-0644}" "$f" "$to/.$f.new"
	mv -f "$to/.$f.new" "$to/$f"
done
[ -n "$owner" ] && chown -R "$owner:$owner" "$to"
command -v restorecon >/dev/null && restorecon -R "$to" || true
du -sh "$to"
