#!/bin/bash
# LibreOffice core for WASM with Basic, VBA and the Basic IDE (osada, Round 28):
# patch-scripting.py's changes, then autogen, fetch, build (nice, 5 jobs).
#   stage: all (default) | configure | build
set -euxo pipefail
source /w/emsdk/emsdk_env.sh
export QT5DIR=/w/qt5-install CCACHE_DIR=/w/.ccache CCACHE_MAXSIZE=30G
cd /w/lo-core
python3 /w/scripts/patch-scripting.py /w/lo-core
stage=${1:-all}
if [ "$stage" = all ] || [ "$stage" = configure ]; then
cat > autogen.input <<'EOF'
--host=wasm32-local-emscripten
--enable-qt5
--disable-gen
--disable-gtk3
--with-package-format=emscripten
--with-wasm-module=calc writer impress
--disable-debug
--enable-scripting
--enable-ccache
--with-build-platform-configure-options=--enable-ccache
--with-external-tar=/w/lo-tarballs
--with-parallelism=5
--with-theme=colibre
--with-vendor=osada
EOF
mkdir -p /w/lo-tarballs
./autogen.sh
grep -E '^export (DISABLE_SCRIPTING|ENABLE_WASM_STRIP|ENABLE_QT5)=' config_host.mk || true
nice -n 15 make fetch
fi
if [ "$stage" = all ] || [ "$stage" = build ]; then
nice -n 15 make build
ls -la workdir/installation/LibreOffice/emscripten/ instdir/program/soffice.* 2>/dev/null || true
fi
echo lo-done
