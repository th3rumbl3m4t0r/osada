# More machines

Nodes can be added at any time: more edges in other places, nodes that store files, nodes that
run sites. Each joins with a one-time **token** made on the first node.

## The first node dials the new one

The usual way, and it needs nothing forwarded on a router at home. Install the package on the new
machine first. Then, on the first node:

```
osada-setup token --name edge2 --at 203.0.113.7
```

It prints the token and the line to run on the new machine, such as

```
osada-setup node --name edge2 --token osada-join.… --edge --firewall
```

The new node waits. The first node dials it within seconds, lets it in and keeps that link from
then on. A token is good for an hour.

An **edge** gets a copy of every certificate by itself. Add its addresses to the public name's
DNS; admin → dns shows what is missing.

## The new node dials the first one

For a node that the first node cannot reach, but that can reach the first node: `token` without
`--at`, then on the new machine

```
osada-setup node --name store2 --token osada-join.… --peer <first node's name>@<its address>:7441
```

UDP 7441 must be open on the first node's side.

## A machine in a private network

A machine that reaches only one node of the cluster, and maybe nothing else, not even the
internet: `token` without `--at`, then on the machine

```
osada-setup node --name lab1 --token osada-join.… --peer <that node>@<its address in that network>:7441
```

Use 7442 when that node is the edge on the first node's machine. That node passes the join on to
the first node, and the other nodes reach the new one **through** it. Admin → nodes draws these
routes.

## A first node without an edge of its own

Make an edge on another machine (above), set the DNS, then on the first node:

```
osada-setup cert --names osada.example.org
```

or admin → nodes → certificates. The first name of the first certificate becomes the instance's
name, `OSADA_PUBLIC_URL` and `OSADA_OIDC_ISSUER` in `/etc/osada/osada.env`.

## How the nodes find each other

- `token --at` puts the new node's address on the first node's own **dial list**. The first node
  keeps dialing it, invites the new node there for the join, and keeps the link afterwards.
  `osada dial --data /var/lib/osada/node` shows the list; `--add` and `--remove` change it.
- The address a node was reached at becomes its **link** in node control (admin → nodes → its
  card), and for an edge also its public IPv4.
- Every node keeps a link to every node that has a link: the edges reach each other directly, for
  certificates and for sites on another node.
- `--peer name@host:port` makes a node dial that address itself (as the first node's
  `OSADA_PEERS`).
- Nodes without a link between them reach each other **through other nodes**. Every node tells the
  others which links it has, and each finds the shortest way. A node's card sets its uplinks, "no
  default route", and per link: prefer, normal, backup or off.

## What the new node does

A node's **roles** decide what it does. Set them on its card in admin → nodes, or paint them on the
map. See [nodes and the map](/admin/nodes).
