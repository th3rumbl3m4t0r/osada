# Architecture

This page is a short tour of how osada is built. The full design, with every decision, is
`docs/ARCHITECTURE.md` in the sources.

## One program, many nodes

`osada` is one Rust program (tokio, axum, rustls, quinn, SQLite). Every running copy is a **node**
with a data folder of its own. Nodes form a **cluster**:

- a **cluster log**, replicated among the `voter` nodes, holds what must be agreed everywhere: the
  nodes and their roles, the OU tree, which node is the authority for what (**node control**),
  sign-in rules, sites, certificates, settings;
- **collections** hold the data: one per account per module, plus shared ones (the directory, chat
  rooms, the wiki). Each is a hash-chained log with epochs and fencing, one **authority** that takes
  its writes, and replicas that follow. A planned handover moves the authority without losing a
  write; a replica's divergent tail is cut into a recovery area;
- **node links** over QUIC, with mutual TLS from the cluster's own CA (made at `init`; a node joins
  with a one-time token and checks the CA by the token's fingerprint). Post-quantum (0.3.36): a CA on
  SLH-DSA-SHA2-256s, node certificates on ML-DSA-87, key exchange X25519 + ML-KEM-1024 + Classic
  McEliece (osada's own TLS group 0xFE60, pqkx.rs; the McEliece key fetched once over a link). Either side dials, one link per
  pair, with keep-alives. A link-state protocol finds routes **through** other nodes for nodes without
  a direct link.

## The node's store

An ordered key-value store on SQLite (`src/kv/`), plus SQLite databases of the modules: the files
database (`shelf.db`), the logs (`logs/logs.db`), the search index (`search.db`).

## Identity

The directory and credentials are collections per OU. Sign-in is a password plus, where the OU
asks, TOTP or FIDO2 (security keys and passkeys; tier 0: FIDO2 only). Only the `idp` nodes that
keep an OU's secrets sign its tokens; a sign-in elsewhere is proxied to them. Roles (RBAC) are
granted over OU subtrees. osada is also an OpenID Connect provider for other programs.

## Files

Files live in **stores** behind one interface (a node's disk, a storage group's chunks, SFTP), under
homes and group folders. Access is resolved per request (home, group, mount, share, everyone, public
link, federation), then the file's **classification** is checked against the way it was reached.
Editors save through a three-way merge; the office for OpenDocument and the older formats is LibreOffice compiled to WebAssembly, with
osada's merge of documents, spreadsheets and presentations around it. WebDAV and the files API are
other doors to the same stores.

## Edges

An edge answers https and relays requests over the link to the node that should answer (the first
node, or the node that runs a site). It keeps a copy of osada's pages and, with the cache roles, of
files and public links. TLS for the mail host is passed through to Stalwart with PROXY v2.

## Logs

Every node writes its lines (auth, admin, http, files, actions) and ships them in batches to the logs
authority, which keeps them in SQLite with typed columns. Queries are sift-style pipes compiled to
one read-only SQLite query; rules run there and can ban addresses on every edge.

## The pages

Plain JavaScript modules with no build step (`static/` for the account and admin pages, `static1/`
for files, wiki and the rest), the x11 look (`static/x11.css`): night and day palettes and one
accent colour.

## Testing

`cargo test` runs the unit tests, among them a **simulation** of 1 to 5 nodes on a network with
delays, loss, duplicates and partitions, crashes, promotions and handovers, from one seed, checking
the replication's invariants. Integration tests start throwaway nodes and drive them over HTTP and
through headless Chromium (`tests/`).
