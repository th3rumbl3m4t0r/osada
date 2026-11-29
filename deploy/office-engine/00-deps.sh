#!/bin/bash
# Inside the lowasm container (ubuntu 24.04): the build tools LibreOffice's
# cross build and Qt need, then emsdk 4.0.10 (LibreOffice's README.wasm.md).
set -euxo pipefail
export DEBIAN_FRONTEND=noninteractive
apt-get update -q
apt-get install -y -q --no-install-recommends \
  build-essential git ca-certificates curl wget python3 python3-dev python3-setuptools \
  autoconf automake libtool pkg-config bison flex gperf zip unzip xz-utils bzip2 \
  ccache nasm xsltproc libxml2-utils perl make cmake ninja-build file rsync \
  libfontconfig-dev libxml2-dev libxslt1-dev locales patch
locale-gen en_US.UTF-8 || true
cd /w
if [ ! -d emsdk ]; then git clone https://github.com/emscripten-core/emsdk.git; fi
cd emsdk
./emsdk install 4.0.10
./emsdk activate 4.0.10
echo deps-done
