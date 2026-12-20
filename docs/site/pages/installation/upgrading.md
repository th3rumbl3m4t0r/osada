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
