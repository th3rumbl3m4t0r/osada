# The office's engine: LibreOffice for WASM with Basic, VBA and the Basic IDE (Round 28)

ZetaOffice's CDN build (what /web/zetaoffice/ had until Round 28) has no Basic at all: LibreOffice
switches scripting off for every WASM build (configure.ac's wasm-strip block; the distro config's
`--disable-scripting`). These scripts build LibreOffice core (master) for WASM with it on, in an
Ubuntu 24.04 container (podman) on a build host (build1: /data/lowasm, the container `lowasm`,
`/w` = /data/lowasm; a 32 GB swap file there: soffice.wasm's optimizer, wasm-opt -O3, takes about
7 GB and 30-50 minutes).

- `00-deps.sh`: build tools, emsdk 4.0.10 (as static/README.wasm.md says). Also needed (installed
  later by hand): libarchive-zip-perl gettext zlib1g-dev libexpat1-dev.
- `01-qt.sh`: Qt 5.15.2 for WASM with threads (allotropia's 5.15.2+wasm), to /w/qt5-install.
- `patch-scripting.py` (run by the build scripts; each patch applies once):
  1. configure.ac keeps scripting with wasm-strip;
  2. native-code.py lists the scripting components a static build needs (basctl, dlgprov,
     protocolhandler, stringresource, msforms, Writer's VBA);
  3. the Basic IDE's menus, toolbars and dialogs in the file system image;
  4. master's slideshow stub without avmedia (a renamed parameter);
  5. the WASM UNO bridge's call stubs for VBA's API too (oovbaapi), else a VBA call such as
     `Cells(r, c)` fails ("Wasm bridge cannot fill virtual function slot with signature …");
  6. that error names the interface member it is for;
  7. wasmbridgegen makes the vtable slots as the bridge lays them out at run time for interfaces
     with several bases (VtableFactory's BaseOffset; upstream counts each further base from 0:
     wrong for most of VBA's interfaces, e.g. `ooo.vba.excel.XWorksheet::Move`).
- `02-lo.sh [configure|build]`: autogen (--enable-qt5 --disable-gen --disable-gtk3
  --with-wasm-module="calc writer impress" --enable-scripting …), fetch, build. vcldemo is linked
  too and its optimizer wants 4 GB beside soffice's: on a small host, stop it (it is not needed).
- `03-relink.sh`: after a change to the bridge (patches 5, 6): its stubs, its library, soffice.
- `04-bridgegen.sh`: after a change to wasmbridgegen (patch 7): the build tool, then 03-relink.sh.
- `chain.sh`: Qt, then LibreOffice.

The result is instdir/program/soffice.js, .wasm, .data, .data.js.metadata: for /web/zetaoffice/
(`ZETA_DIR=<folder> deploy/zetaoffice-site.sh <site folder> [owner]`) and for the desktop app
(`ENGINE=<folder> desktop/build.sh <out>`). Tested by `OFFICE_MACROS=1 ZETA=<folder>
tests/office28.sh` (Basic and VBA: a macro run when a file opens, macros run, a VBA function in a
cell, an .xlsm saved with its VBA, their change to the code merged in).
