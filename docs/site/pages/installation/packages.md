# The packages

As root, on every machine that is to run osada.

## Rocky Linux, AlmaLinux, RHEL, CentOS Stream 9 and 10

```
curl -fsSL -o /etc/yum.repos.d/osada.repo https://repo.th3rumbl3.com/osada.repo
dnf install -y osada
```

## Fedora 44

```
curl -fsSL -o /etc/yum.repos.d/osada.repo https://repo.th3rumbl3.com/osada-fedora.repo
dnf install -y osada
```

`dnf` asks once to trust the repository's key, `RPM-GPG-KEY-osada`. Its fingerprint is on
[repo.th3rumbl3.com](https://repo.th3rumbl3.com/). The `.repo` files say `metadata_expire=1h`, so
a plain `dnf update` sees a new release within the hour. A `.repo` file fetched before that
setting existed keeps dnf's default of 48 hours: fetch it again once.

## Debian 12, 13 and Ubuntu 22.04, 24.04, 26.04

```
apt-get update && apt-get install -y curl ca-certificates
curl -fsSL -o /usr/share/keyrings/osada.gpg https://repo.th3rumbl3.com/osada.gpg
curl -fsSL -o /etc/apt/sources.list.d/osada.sources https://repo.th3rumbl3.com/osada.sources
apt-get update && apt-get install -y osada
```

## Other Linux systems

Any x86_64 Linux with systemd and glibc 2.34 or newer: the tarball
`osada-<version>-linux-x86_64.tar.gz` from the repository, signed (`.asc`) with the same key. It
has the same program and `./osada-setup`, which puts the program at `/usr/local/bin/osada`. Use
`./osada-setup` wherever this wiki says `osada-setup`.

## What each package is

| package | what |
|---|---|
| `osada` | the program (`/usr/bin/osada`) and `osada-setup`, which makes a node: the first one, an edge, another node, certificates. |
| `osada-mail` | mail: pulls in `stalwart` and what `osada-setup mail` needs |
| `stalwart` | Stalwart, the mail and groupware server, as released upstream (AGPL-3.0), in `/opt/stalwart` |
| `osada-office` | [the office](/using/office) for the browser, WordCraft, GridCraft and DeckCraft: only files, for the node people open osada on (EL, Fedora: comes with `osada`; Debian, Ubuntu: `apt-get install osada-office`) |
| `osada-desktop` | the [desktop app](/desktop/), EL 10 and Fedora 44 (0.4, GTK 4) and EL 9 (0.2.5), for the people rather than the servers |
| `osada-craft` | the same office for the desktop app, in windows of its own (EL 10 and Fedora 44) |
| `osada-sync` | [synced folders](/using/sync) on a computer (EL, Fedora, Debian, Ubuntu) |
| `maildot` | a mail and calendar app for the desktop (GTK 4) for Stalwart over JMAP, EL 10 and Fedora 44 ([source](https://github.com/th3rumbl3m4t0r/jmaildot)) |

FreeBSD 15 has a pkg repository of its own with the desktop app, maildot and osada-sync (not the
server): see [the desktop app](/desktop/#freebsd).

Nothing starts by itself after the install. `osada-setup` (next pages) makes the node, its
settings (`/etc/osada/osada.env`) and its services. `dnf upgrade` and `apt-get upgrade` bring new
versions and restart the services that run.

## Without a way to the repository

Copy the packages over and install the files:

```
dnf install ./osada-<version>.el10.x86_64.rpm
apt-get install ./osada_<version>_amd64.deb
```
