# Upgrading

On every node, **the edges first and the first node last**:

```
dnf upgrade osada
```

or on Debian and Ubuntu

```
apt-get update && apt-get install --only-upgrade osada
```

The services that run are restarted on the new program. `osada-setup upgrade` restarts them again
and shows their state. From a tarball: `./osada-setup upgrade` in the new one.

## Seeing a new release

The repository's `.repo` files say `metadata_expire=1h`, so `dnf upgrade` sees a release within the
hour. A `.repo` file from before that setting keeps dnf's 48 hours: fetch it again once
([the packages](/installation/packages)).

The program's version: `osada --version`, or hover the header `osada // <instance>` in the pages.
The [desktop app](/desktop/) shows its own version as the first item of its osada menu.

## What changes need

Upgrades are drop-in: settings and data stay, and anything that has to change in the data
changes at the first start. The [releases](/project/releases) page says what each version brings.
An upgrade of mail is a separate package (`stalwart`) and follows upstream's releases.
Stalwart 0.16 to 1.x is a move of its data first: see [mail](/installation/mail), "Stalwart 0.16
to 1.x".

## The tighter sandbox on a node set up before 0.3.44

`osada-setup` writes it into the units of new nodes; it does not change units that are there. To give
a node the same, put this into `/etc/systemd/system/osada.service.d/sandbox.conf` on the first node,
and into `/etc/systemd/system/osada-node.service.d/sandbox.conf` for the other nodes and the edge

```
[Service]
PrivateDevices=yes
ProtectKernelTunables=yes
ProtectKernelModules=yes
ProtectKernelLogs=yes
ProtectControlGroups=yes
ProtectClock=yes
ProtectHostname=yes
RestrictSUIDSGID=yes
RestrictRealtime=yes
RestrictNamespaces=yes
LockPersonality=yes
RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6 AF_NETLINK
SystemCallArchitectures=native
SystemCallFilter=@system-service
SystemCallErrorNumber=EPERM
MemoryMax=80%
```

then `systemctl daemon-reload` and restart that service. Not for the web agents
(`osada-web-agent`, `osada-node-web-agent`): they run the sites' containers. Where something else
that needs memory shares the machine, such as the mail server, a smaller `MemoryMax` leaves it room.
