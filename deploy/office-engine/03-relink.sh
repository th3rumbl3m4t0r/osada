#!/bin/bash
# after a change to the WASM bridge (patch 5): its stubs made again, its library, soffice linked
# (not the rest: vcldemo is not needed and its optimizer wants 4 GB beside soffice's)
set -euxo pipefail
source /w/emsdk/emsdk_env.sh
export QT5DIR=/w/qt5-install CCACHE_DIR=/w/.ccache CCACHE_MAXSIZE=30G
cd /w/lo-core
python3 /w/scripts/patch-scripting.py /w/lo-core
nice -n 15 make CustomTarget_bridges/gcc3_wasm
grep -c . workdir/CustomTarget/bridges/gcc3_wasm/generated-cxx.cxx
nice -n 15 make Library_gcc3_uno
nice -n 15 make Executable_soffice_bin
ls -la instdir/program/soffice.*
echo relink-done
