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
