# One machine

The simplest osada: the first node and its edge on one machine with a public address.

```
osada-setup first --edge --public-name osada.example.org --firewall
```

This makes two nodes:

| node | account | data | listens on |
|---|---|---|---|
| the first node, named after the machine (`--name` sets another) | `osada` | `/var/lib/osada` | its pages on `127.0.0.1:8096`, its link on UDP 7441 |
| its edge, `<name>-edge` | `osada-node` | `/var/lib/osada-node` | TCP 443 and 80, its link on UDP 7442 |

## DNS and the certificate

Point `osada.example.org` at the machine: an A record, and AAAA for its IPv6 address. Within a
minute or two of DNS answering, the edge has a Let's Encrypt certificate for the name.

## The first sign-in

Open `https://osada.example.org/` and sign in as `admin`, with the password from

```
cat /var/lib/osada/node/first-admin
```

Change it on the account page (your name at the top right). Turn on a second factor there too: an
authenticator app (TOTP) or a security key.

::: tip Before DNS answers
The pages are reachable over SSH: `ssh -L 8096:127.0.0.1:8096 root@<the machine>`, then
`http://localhost:8096/`.
:::

## On a local network only

A first node whose pages are plain http on the local network, with no edge in between:

```
osada-setup first --http 0.0.0.0:80
```

Its pages are then at `http://<the machine>/`. Browsers allow security keys and passkeys only over
https or at `http://localhost`, so on such a node accounts use passwords and TOTP.

## What `osada-setup` leaves behind

- `/etc/osada/osada.env`: the first node's settings (`OSADA_DATA`, `OSADA_BIND`,
  `OSADA_PUBLIC_URL`, `OSADA_OIDC_ISSUER` and the rest);
- the services `osada` and `osada-web-agent` (as root: containers, disks) for the first node, and
  `osada-node` and `osada-node-web-agent` for the edge;
- the cluster: OUs `users`, `web` (where new sites go) and `services` under the organisation.

`osada-setup` never deletes anything. Run again, it keeps existing settings and units and writes a
new one beside as `.new`. `--dry-run` shows what it would do.
