#!/bin/bash
# Qt 5.15.2 for WASM with threads (allotropia's branch with the WASM fixes),
# as LibreOffice's static/README.wasm.md says; installed to /w/qt5-install.
set -euxo pipefail
source /w/emsdk/emsdk_env.sh
cd /w
if [ ! -d qt5 ]; then
  git clone -b 5.15.2+wasm https://github.com/allotropia/qt5.git qt5
fi
cd qt5
[ -f qtbase/configure ] || ./init-repository --module-subset=qtbase
mkdir -p /w/qt5-build && cd /w/qt5-build
if [ ! -f Makefile ]; then
  /w/qt5/configure -opensource -confirm-license -xplatform wasm-emscripten -feature-thread \
    -prefix /w/qt5-install -nomake tests -nomake examples -no-pch \
    QMAKE_CFLAGS+=-sSUPPORT_LONGJMP=wasm QMAKE_CXXFLAGS+=-sSUPPORT_LONGJMP=wasm
fi
nice -n 15 make -j5 module-qtbase
nice -n 15 make -j5 -C qtbase install
ls /w/qt5-install/lib | head
echo qt-done
