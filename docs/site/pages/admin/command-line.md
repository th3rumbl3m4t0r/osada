# The command line

Two programs: `osada-setup`, which makes nodes, and `osada` itself.

## osada-setup

| command | what |
|---|---|
| `osada-setup first [--name <node>] [--edge [--address <addr>] [--edge-name <node>]] [--public-name <name>] [--http 127.0.0.1:8096] [--link 0.0.0.0:7441]` | a new cluster: this machine is its first node. `--edge` adds an edge on this machine (443, 80, its link on 7442); `--public-name` names the instance and, with `--edge`, gets its certificate |
| `osada-setup token --name <node> [--at <its address>] [--roles edge-http,idp,store,blob,worker] [--hours 1]` | on the first node: a one-time token for another node. With `--at` the first node dials it |
| `osada-setup node --name <node> --token <token> [--edge] [--peer <a node>@<host>:<port>] [--link 0.0.0.0:7441]` | another machine joins |
| `osada-setup cert --names <name>[,<more>] [--cert <id>] [--issuer-node <edge>]` | on the first node: a Let's Encrypt certificate for the names, issued by an edge and copied to the others |
| `osada-setup mail [--domain <domain>] [--host <mail host>] [--contact <address>] [--no-oidc]` | on the mail machine: Stalwart set up whole ([mail](/installation/mail)) |
| `osada-setup upgrade` | this package's program in place of the installed one, the services restarted |

Every command takes `--firewall` (open the ports in firewalld or ufw) and `--dry-run` (show what it
would do). `osada-setup` never deletes anything.

## osada

Run the node commands as the node's account, with its data folder: `runuser -u osada -- osada …
--data /var/lib/osada/node` on the first node, `runuser -u osada-node -- osada … --data
/var/lib/osada-node/node` on another node.

| command | what |
|---|---|
| `osada serve` | the first node, from `/etc/osada/osada.env` (what the `osada` service runs) |
| `osada serve --data <dir> --listen <host:port> [--peer <name>@<host:port>]… [--http <host:port>]` | another node (what `osada-node` runs) |
| `osada rescue <user> [--admin] [--create]` | a new password for an account, printed; `--admin` makes it an administrator over the whole organisation, `--create` makes the account. The running node does it within seconds |
| `osada dial --data <dir> [--add <name>@<host:port>] [--remove <host:port>]` | the addresses this node keeps dialing |
| `osada token --data <dir> --node <name> --roles <roles> [--hours <n>] [--dial <host:port>]` | a join token (what `osada-setup token` uses) |
| `osada join --data <dir> --token <token> [--peer …] [--listen …] [--wait <minutes>]` | join a cluster (what `osada-setup node` uses) |
| `osada cluster --data <dir>` | what the cluster log says, and the handovers node control still wants |
| `osada web import <sites.json> [--data <dir>]` | sites and certificates for node control, from a file (below) |
| `osada pieces-open --manifest <file> --key <secret.key> --pieces <dir>[,<dir>…] --out <file>` | a file of a storage group rebuilt from folders of pieces, with no node running |
| `osada version` | the version and the licence |
| `osada help` | all of it |

### osada web import

Adds sites (and certificates) to node control from a JSON file, as admin → web would. The running
node does it and answers in `web-import.done` or `web-import.failed` in its data folder. A static
site exposed on two edges behind Cloudflare:

```
{"wiki": {"title": "the wiki", "node": "edge1",
  "site": {"names": ["wiki.example.org"], "exposed_on": ["edge1", "edge2"],
           "content": {"kind": "static"}, "front": "cloudflare"}}}
```

A certificate for it, issued by `edge1` and copied to `edge2`:

```
{"certs": {"wiki": {"names": ["wiki.example.org"], "issuer": "edge1", "copies": ["edge2"]}}}
```

The site's files go into `<data>/web/<site>/` on the node it runs on.

## Where things are

| what | where |
|---|---|
| the program | `/usr/bin/osada` (from a tarball: `/usr/local/bin/osada`), `osada-setup` |
| first node: settings, data | `/etc/osada/osada.env`; `/var/lib/osada` (files, `shelf.db`, `node/`) |
| first node: its pages | `OSADA_BIND` in osada.env: `127.0.0.1:8096`, or what `--http` gave |
| first node: services | `osada`, `osada-web-agent` (as root: containers, disks) |
| other nodes: data, services | `/var/lib/osada-node/node`; `osada-node`, `osada-node-web-agent` |
| logs of the programs | `journalctl -u osada`, `-u osada-node`, `-u osada-web-agent`, `-u osada-node-web-agent` |
| the first administrator's password | `/var/lib/osada/node/first-admin` |
| mail | `/opt/stalwart` (`etc/stalwart.env`, `etc/dns-records.txt`), service `stalwart` |
