# Building from source

## The program

Rust 1.89 or newer (edition 2024), a C compiler and libclang. SQLite is built in, with its bindings
made by bindgen. On EL: `dnf install gcc clang-devel`.

```
cargo build --release          # target/release/osada
cargo test --release --lib     # the unit tests, the cluster simulation among them
```

A first node to try:

```
OSADA_DATA=$PWD/dev-data OSADA_BIND=127.0.0.1:8096 OSADA_NODE=dev target/release/osada serve
```

The administrator's password is then in `dev-data/node/first-admin`. `osada --help` lists the
commands.

## The packages

`packaging/build-repo.sh` builds everything in podman: the program on Rocky 9 (so it runs on glibc
2.34 and newer), signed RPMs for EL 9, EL 10 and Fedora, the `.deb`s and the apt repository, the
tarball, and the repository's page.

## The Craft editors

`office/` has osada's part of WordCraft, GridCraft and DeckCraft: `sync` (the live document, on
[Loro](https://loro.dev)), `word`, `grid`, `deck` (each app's document in it), `host` (the app's way to
osada, in a page or under osada desktop) and `patches/` (one small patch per app).
`deploy/craft/craft.lock` pins the apps' versions; its `PIN` is what an osada, its `osada-office` and
its `osada-craft` have in common.

```
deploy/craft/craft.sh fits      # how the patches would do on what the apps are today: which files need a hand
deploy/craft/craft.sh bump      # the newest releases into craft.lock, a new PIN
deploy/craft/craft.sh fetch     # their sources, patched; it names what to mend by hand (then: craft.sh diff <app>)
deploy/craft/craft.sh image     # the build container
deploy/craft/craft.sh all       # the browser and the desktop builds
deploy/craft/craft.sh site      # what osada serves
tests/office/run.sh <osada> <osada-desktop>     # everything tried
deploy/craft/craft.sh rpm       # osada-craft and osada-office
```

`tests/office/run.sh` runs the engines' tests (several people making random changes at once, the
connection going, the file changed underneath), then a real osada with browsers and with the native
apps. Whatever changes in the apps or in `office/` needs a new `PIN`: browsers keep what is under one.
The apps' own updaters are off in these builds: a newer one comes with a newer osada.

## The office engine

`deploy/office-engine/` builds LibreOffice for WebAssembly with Basic and VBA (patches to its WASM
bridge). `deploy/zetaoffice-site.sh` puts it, with osada's page around it (`web/zetaoffice/`), into
a site's folder.

## The desktop app

`desktop-gtk/` is the desktop app since 0.3: GTK 4 in Rust, its RPM (`packaging/build-rpm.sh`, EL 10
and Fedora 44), its FreeBSD package (`packaging/freebsd/pkg.sh`) and its end-to-end tests
(`test/run.sh`, against an osada drop-in in a container with headless weston). `desktop/` is the
Electron app (0.2), kept for EL 9.

## This wiki

`docs/site/`: the pages in Markdown (`pages/`), their order (`toc.txt`), the look (`theme/`), and
`build.py`, which makes the static site with nothing but Python's standard library:

```
python3 -I docs/site/build.py /tmp/wiki
```

## The layout of the sources

| where | what |
|---|---|
| `src/` | the node: cluster log, replication, node control, links, the web front, edges, sites, mail admin, logs |
| `src/osada1/` | files, wiki, sharing, public links, classification, search, WebDAV, OIDC provider, federation |
| `static/`, `static1/` | the pages (plain JavaScript, no build step) |
| `web/zetaoffice/` | the office page around LibreOffice |
| `deploy/office-engine/` | the office engine's build |
| `desktop-gtk/` | the desktop app (GTK 4, Rust) |
| `desktop/` | the desktop app 0.2 (Electron, EL 9) |
| `packaging/` | `osada-setup`, the RPM specs, Debian packaging, the repository's build, INSTALL.md |
| `deploy/selinux/` | an SELinux policy (not packaged yet) |
| `docs/` | the design, the API, OIDC and federation documents, this wiki |
| `tests/` | integration tests: throwaway nodes driven over HTTP and through a headless browser |
