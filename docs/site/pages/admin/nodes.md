# Nodes and the map

Admin → **nodes** lists every node of the cluster: its name (editable; ids are GUIDs), roles,
links, state, what it keeps and what it exposes. A click opens a node's **card**.

## Roles

What a node does is the sum of its roles:

| role | what |
|---|---|
| `voter` | a member of the cluster log (1, 3 or 5 per cluster) |
| `idp` | signs people in and issues tokens; keeps the credentials of the OUs it is given |
| `store` | keeps collections: the directory, chat, wiki, links and the like, as authority or replica |
| `blob` | stores the content of files |
| `edge-http` | answers https and http for the public names |
| `edge-mail` | passes mail's TLS through to Stalwart |
| `cache` | keeps copies of files people fetch through it |
| `public-cache` | also keeps copies of new public links, fetched before anyone asks |
| `worker` | parsing, indexing, previews |

A single-node cluster has every role.

## Node control

**Node control** decides which node is the **authority** for what: per domain (sign-in and
directory, files, wiki, links, chat, mail, logs) and per OU, within rules per node: *always*,
*may*, *never*. A change is checked before it is written, and what has to move (a handover) is
done by itself. Problems show in words at the top of the page.

## The map

**nodes → map** draws one box a machine and the links between them, without crossing lines: the
round trip of each link and what it carried over the last minute and the last 10 minutes. There is
a map per module, too.

Right click (or hold) a node on the map to **paint** it: its modules, the default authority, its
uplinks.

## Links and routes

Nodes link over QUIC with the cluster's certificates; either side dials. Nodes without a direct
link reach each other **through other nodes**, by the shortest way. A node's card sets:

- its **uplinks**: the first, then failovers;
- **no default route**: other nodes do not route through it;
- per link: **prefer**, **normal**, **backup** or **off**. An only link turned off stays the last
  resort: a wrong setting never cuts a node off.

## Drives

A node's card lists its drives. **keep files here** on a mounted volume of its own: the node's root
agent makes `<volume>/osada-<node id>`, lets the service write there and restarts it. Edges keep
their copies there.

## What the edges keep

Every edge answers osada's own pages and their static files from its copy, refreshed in the
background, so the site is quick even when the first node's line is slow. Its card sets how many GB
of files it keeps (roles `cache`, `public-cache`).

Where a file comes from: under 1 MB from the first node; up to 250 MB from another edge that has
it; above that from whichever of the first node and the edges is quickest and least busy (each link
is measured once a week).

## Exposed

The **exposed** column and a node's card show what listens beyond loopback on each node, and what
another node can reach at its public addresses: osada's own (relays, the link port, sites) and the
rest (sshd, mail), checked every hour or with **check now**.

## Log shipping

Each node sends its log lines to the logs authority in batches. A node's card sets the batch: 500
lines by default, about 1,900 lines a second; more for a busy node.

## You are connected here

The page marks the node you are connected to. Hovering `osada // <instance>` in the header shows
the same.
