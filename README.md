# osada

Self-hosted files, wiki, sign-in and groupware for a household or an organisation, in one Rust
program: on one machine, or spread over several (a **first node** that keeps the data, at home
or anywhere, and **edges** with public addresses that answer https and relay to it over QUIC).

- **Files**: folders per user and per group, versions, sharing with people (by name or UPN,
  `name@your-domain`) and by public links, sync for the phone app, pictures, previews of many
  formats; homes and group folders on a node's disk or in a storage group (data and parity
  pieces over the nodes, sealed at rest). A file or folder can also be shared with **everyone**
  on the instance. **WebDAV** at `/dav/` (with locks) for GNOME Files, LibreOffice and other
  clients, signed in with app passwords made in the settings.
- **Classification** of files and folders: *for internal use* (no public links), *restricted*
  (named people only, here or on other instances), *confidential* (named people of this
  instance only). A folder's level covers what is in it. Editors raise it; the owner or an
  admin lowers it. It is checked when a share or link is made and on every use. Every open of a
  restricted or confidential file can be logged, whatever the log level; the files log has a
  `class` column.
- **Search** (`/search`) over every file a person may open (their own, their groups', what is
  shared with them by name or with everyone): by name, by words in the file (Word, Excel with
  or without macros, PowerPoint, OpenDocument, RTF, PDF (read by osada itself), plain text; accents
  ignored, "phrases", -word) or by a regular expression. A full-text index (SQLite FTS5) takes a
  change in within seconds.
- **Editors that save by themselves** and take in what others save meanwhile (a three-way
  merge): text, Markdown, CSV, rich text.
- **The office**: Word, Excel and PowerPoint files open in WordCraft, GridCraft and DeckCraft
  (ArtCraft's, with osada's part built in: `office/`, `deploy/craft/`; the package `osada-office`):
  several people in one document at the same time, every change at once with everyone, one's own
  undo, saved into the file by itself. Without a connection a file nobody else has goes on being
  edited; a shared one can be checked out. The other formats (OpenDocument, the old Office ones,
  drawings) open in LibreOffice compiled to WebAssembly (`deploy/office-engine/`), with Basic and
  VBA macros when the person says so, merged by sheet, row and cell, paragraph and table, slide and
  shape; so do Word's, Excel's and PowerPoint's where somebody wants it.
- **A desktop app** (`osada-desktop`, `desktop-gtk/`): a GTK 4 app in Rust for EL 10, Fedora 44
  and FreeBSD 15, in osada's look. A file opens in a program on the computer, locked in osada
  while it is open, and every save goes back up at once; with `osada-craft` (EL 10 and Fedora) the
  same office in windows of its own, without a web engine; osada in GNOME Files, mail and calendar
  with maildot. Its settings set up **synced folders**. EL 9 keeps 0.2.5, the Electron app
  (`desktop/`).
- **Synced folders** (`osada-sync`, a small program of its own, for Linux and FreeBSD): a folder
  on a computer kept the same as a folder in osada, both ways, on every computer (a KeePass
  database saved on one is on the others within seconds); the newer change wins, the other is
  kept for 30 days. A file only looked at in osada's pages follows its changes too.
- **Calendar**: month, week, day and agenda; calendars shared, coloured and shown beside yours;
  repeating events, reminders, invitations and answers, everyone's availability and the next
  time all are free. **Status** (available, busy, away, …) from working hours and the calendar.
- **Looks and themes**, each person's own and kept with their account: *x11* (one line of menus
  at the top, monospaced, no motion) or *modern* (a menu at the left with an icon for everything,
  narrowed to its icons by the arrow at its top, admin's tabs under admin, night / day / as the
  device, soft corners and motion; plain JavaScript). Anyone can write a **theme**, a style sheet
  over either look (previewed on the page while written), and share it with everyone on the
  instance; themes load nothing from elsewhere and run no scripts.
- **Wiki** in several languages, with a built-in guide (`docs/wiki/osada`).
- **Documentation**: https://wiki.th3rumbl3.com, from installation to the API, built from
  `docs/site` (`python3 docs/site/build.py`, the Python standard library only).
- **Sign-in**: accounts, groups, organisational units and roles; TOTP and security keys; an
  OpenID Connect provider for other programs (webmail, mail clients, your own apps); sign-in
  from outside limited per account to networks you name; fail2ban-like bans on every edge.
- **Chat**: rooms and direct messages, live, with pictures and files.
- **Mail** through [Stalwart](https://stalw.art) 1.3: `osada-setup mail` sets it up whole (the
  domain, Let's Encrypt, the submission port, the webmail, sign-in through osada; a Stalwart 0.16
  moves to 1.x with stalwart-migrate, as packaging/INSTALL.md says); the webmail (maildot) opens inside
  osada's own page in your look; the mail server's own settings are in admin → mail; osada keeps
  the domains and mailboxes, every account's UPN is an address of its mailbox, and each person makes the app
  passwords for their mail programs on their account page. Stalwart's own logs, if you want them,
  with the others: sign-ins and its administration, every message's way from its session to the
  mailbox, or which messages each session reads and changes.
- **Modules and permissions**: programs that sign in with osada and module instances get
  permissions per organisational unit, and may act for the signed-in person with one switch; the
  module API (`/api/module/v1/`: whoami, users of an OU, new accounts and changes to them).
- **Sites**: static sites and containers (podman) with their own names and Let's Encrypt
  certificates, served by the edges.
- **Federation** (protocol 1, `docs/FEDERATION.md`): instances that add each other share files
  across, with a public yes/no lookup of a single address and signed requests for the rest; or
  open federation, where every instance finds every other by its name, with a block list.
- **A cluster**: replicated logs per collection, node control (which node keeps what), links
  between nodes over QUIC with the cluster's own CA, routes through nodes (a machine in a private
  network that sees only one node joins through it), the files service on several nodes (a
  leader and replicas, a node takes over), edges that cache, data on nodes without public
  addresses behind them, logs shipped to one place.
- **Post-quantum**: osada's TLS (HTTPS, the edges, ACME, node links) offers X25519MLKEM768 first;
  the cluster's own certificates can move to post-quantum ones (a CA on SLH-DSA, nodes on
  ML-DSA-87 with a Classic McEliece key each, links agreeing on X25519 + ML-KEM-1024 + McEliece):
  `osada pki status`, `pq-init`, `pq-request`, `pq-sign`, `pq-install`, `pq-trust`.

## Install

From the signed repository. Rocky Linux, AlmaLinux, RHEL and CentOS Stream 9 and 10:

    curl -fsSL -o /etc/yum.repos.d/osada.repo https://repo.th3rumbl3.com/osada.repo
    dnf install -y osada

Fedora 44: the same with `osada-fedora.repo`. Debian 12, 13 and Ubuntu 22.04, 24.04, 26.04:

    curl -fsSL -o /usr/share/keyrings/osada.gpg https://repo.th3rumbl3.com/osada.gpg
    curl -fsSL -o /etc/apt/sources.list.d/osada.sources https://repo.th3rumbl3.com/osada.sources
    apt-get update && apt-get install -y osada

Then the first node, on one machine with a public address and a name in the DNS:

    osada-setup first --edge --public-name osada.example.org --firewall

The desktop app and its office, on Rocky Linux, AlmaLinux and RHEL 10 and on Fedora 44 (the same
repository), and synced folders on EL, Fedora, Debian and Ubuntu:

    dnf install -y osada-desktop osada-craft osada-sync

FreeBSD 15 has a pkg repository of its own there with the desktop app, osada-sync and maildot
(the [mail app](https://github.com/th3rumbl3m4t0r/jmaildot)): see
https://wiki.th3rumbl3.com/desktop/#freebsd.

The whole guide, every way to start (one machine; nodes in private networks and edges with
public addresses, in any mix; more nodes), mail, certificates, upgrades:
[packaging/INSTALL.md](packaging/INSTALL.md), also at https://repo.th3rumbl3.com/. Other Linux
systems: the tarball there, with the same program and `./osada-setup`.

## Build

Rust 1.89 or newer (edition 2024), a C compiler and libclang (SQLite is built in, its bindings
made with bindgen; on EL: `dnf install gcc clang-devel`):

    cargo build --release          # target/release/osada
    cargo test --release --lib     # the unit tests, the cluster simulation among them

`target/release/osada serve` with `OSADA_DATA=<folder> OSADA_BIND=127.0.0.1:8096
OSADA_NODE=dev` starts a first node; the administrator's password is in
`<folder>/node/first-admin`. `osada --help` lists the commands (init, token, join, cluster,
rescue, dial, web, …). The packages: `packaging/build-repo.sh` (podman; the program built on Rocky 9, signed RPMs
for EL9, EL10 and Fedora, .debs and the apt repository, and their page).

## Layout

| where | what |
|---|---|
| `src/` | the node: cluster log, replication, node control, links, the web front, edges, sites, mail admin |
| `src/osada1/` | files, wiki, sharing, public links, OIDC provider, federation (the modules from 0.1) |
| `static/`, `static1/` | the pages (vanilla JS, no build step) |
| `web/zetaoffice/` | the office page (LibreOffice compiled to WebAssembly): autosave, the merge, macros; `deploy/zetaoffice-site.sh` puts it on a node |
| `office/`, `deploy/craft/` | the office for Word, Excel and PowerPoint files: osada's part of WordCraft, GridCraft and DeckCraft (rooms, the merge, the bar), the patches to them, and their build (`craft.sh`) |
| `deploy/office-engine/` | the engine's build: LibreOffice for WebAssembly with Basic and VBA (patches to its WASM bridge) |
| `desktop-gtk/` | the desktop app (GTK 4, Rust) from 0.3, its RPM and FreeBSD package |
| `desktop/` | the desktop app 0.2 (Electron) and its RPM |
| `packaging/` | `osada-setup`, the RPM specs and the Debian packaging, the repository's build, INSTALL.md |
| `deploy/selinux/` | an SELinux policy (not packaged yet) |
| `docs/` | ARCHITECTURE.md (the design), API.md, OIDC.md, FEDERATION.md, the wiki guide |
| `docs/site/` | the documentation site (Markdown pages, `toc.txt`, `build.py`, the theme) |
| `tests/` | integration tests: throwaway nodes driven over HTTP and through a headless browser |

## Licence

Copyright (C) 2026 th3rumbl3m4t0r

This program is free software: you can redistribute it and/or modify it under the terms of the
GNU Affero General Public License as published by the Free Software Foundation, version 3 of the
License ([LICENSE](LICENSE)). It is distributed in the hope that it will be useful, but WITHOUT
ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR
PURPOSE. Stalwart, which the `stalwart` package repackages, is its authors' work under the
AGPL-3.0. The office engine is LibreOffice (MPL-2.0) and zetajs (MIT, `web/zetaoffice/`);
WordCraft, GridCraft and DeckCraft, which `deploy/craft/craft.sh` fetches and `office/patches/`
changes, are ArtCraft's (MIT or Apache-2.0); the EL 9 desktop app bundles
Electron (MIT); the Excel files in `tests/data/office28/` come from LibreOffice's tests (MPL-2.0).
