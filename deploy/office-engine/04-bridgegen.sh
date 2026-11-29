#!/bin/bash
# after a change to wasmbridgegen (patch 7): the build tool made again (build side), the bridge's
# stubs made again, its library, soffice linked (03-relink.sh)
set -euxo pipefail
source /w/emsdk/emsdk_env.sh
export QT5DIR=/w/qt5-install CCACHE_DIR=/w/.ccache CCACHE_MAXSIZE=30G
cd /w/lo-core
python3 /w/scripts/patch-scripting.py /w/lo-core
nice -n 15 make gb_Side=build -f /w/lo-core/Makefile.gbuild Executable_wasmbridgegen
ls -la workdir_for_build/LinkTarget/Executable/wasmbridgegen
rm -f workdir/CustomTarget/bridges/gcc3_wasm/{generated-cxx.cxx,generated-asm.s,exports}
bash /w/scripts/03-relink.sh
