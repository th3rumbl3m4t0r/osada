# Synced folders

**osada-sync** keeps a folder on a computer the same as a folder in your osada, both ways, on as
many computers as you like. It is made for things like a KeePass database: save it on one
computer, and the others have it within seconds. It is a small program of its own (no window),
for Linux and FreeBSD.

## Installing it

- **Rocky Linux, AlmaLinux, RHEL 9 and 10, Fedora** (with osada's [repository](/installation/packages)):
  `sudo dnf install -y osada-sync`
- **Debian, Ubuntu**: `sudo apt-get install -y osada-sync`
- **FreeBSD 15**: `pkg install osada-sync`, from osada's FreeBSD repository (see
  [the desktop app](/desktop/#freebsd) for adding it).

## Setting it up

In [the desktop app](/desktop/#synced-folders) (0.2.5 and later; 0.3 signs it in with the computer's own WebDAV password), **settings → synced folders**
does all of this with buttons. By hand:

1. In osada: **settings → desktop app and WebDAV → new password**, named after the computer
   (a [WebDAV password](/using/webdav) of its own, which you can remove there at any time).
2. On the computer, as yourself (not root):

```
osada-sync setup https://your.osada you        # asks for that password
osada-sync add ~/KeePass Home/KeePass           # a folder here, and a folder in osada
```

`Home/KeePass` is a folder in your files in osada, as under `/dav/` in WebDAV; a group folder or a
share works too. A folder that isn't there yet is made, on either side. More pairs can be added the
same way.

3. Keep it running:
   - **Linux**: `systemctl --user enable --now osada-sync`. On a computer nobody logs in to, also
     `sudo loginctl enable-linger you`.
   - **FreeBSD**, as root: `sysrc osada_sync_enable=YES osada_sync_user=you`, then
     `service osada_sync start`. The log is `/var/log/osada-sync.log`.

`osada-sync status` says what the last pass did and any problem, `osada-sync once` does one pass
now, `osada-sync list` shows the pairs and `osada-sync remove ~/KeePass` stops syncing that folder
(nothing is deleted).

## What it does

- A change on the computer is seen at once; osada is looked at every 30 seconds (`interval` in
  `~/.config/osada-sync/config.toml`).
- **Changed on one side**: copied to the other.
- **Changed on both** before either synced: the **newer one wins** (by the file's time), and the
  other is kept in the folder's `.osada-sync/replaced/` as `<name> (replaced <date>).<ext>` for
  30 days (`keep_days`). In KeePassXC, **Database → Merge from database** takes its entries in.
- **Deleted on one side** and unchanged on the other: deleted there too (a file deleted on the
  computer because it went from osada is kept in `.osada-sync/replaced/` as well). Deleted on one
  side but changed on the other: the change wins and the file comes back.
- Every upload says which version it replaces, so a change made in osada meanwhile is never
  overwritten; it is taken up on the next pass.
- A folder that isn't there (a disk not mounted) or that was emptied while osada still has its
  files is refused, so nothing is deleted on the other side.
- Not synced: `.osada-sync`, office and editor lock and swap files, `*.part`, `.DS_Store`,
  `Thumbs.db`, `desktop.ini`; more with `ignore = ["*.bak"]` in the settings.

The password is kept in `~/.config/osada-sync/password` (mode 0600). It goes to osada with every
request, so osada-sync only talks to an `https://` address (or `localhost`).

Older versions of a file in osada come from the [backups](/admin/backups); osada itself keeps
one version of each file, which is why the replaced copies are kept on the computer.
