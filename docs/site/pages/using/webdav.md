# WebDAV

osada speaks **WebDAV** at `/dav/` (classes 1 and 2, with locks), so GNOME Files, LibreOffice on the
computer and other WebDAV programs can open your files in place.

## A password for WebDAV

WebDAV programs never get your osada password. In **settings → desktop app and WebDAV**, make a
password for each program (it starts with `osd-`), named after what it is for. It is shown once.
Each one can be removed on its own.

Then connect to

```
davs://<your name>@<your osada>/dav/
```

(in GNOME Files: other locations → connect to server). The [desktop app](/desktop/) does this for
you with **osada in Files**.

## What is there

`/dav/` lists **Home**, your **group folders**, your **SFTP storage** and **Shared with me**. Each
also has a stable address that does not change with names: `/dav/~home/`, `/dav/~g<group>/`,
`/dav/~m<storage>/`, `/dav/~s<share>/`.

What is shared with everyone is not listed over WebDAV; it is in the browser's files and search.

## Locks

A program that **locks** a file over WebDAV holds it: osada's pages show a 🔒 with who has it open
and in which program, and do not change it meanwhile (uploads, saves, moves and the phone's sync
wait). A lock lasts 10 minutes unless the program refreshes it, an hour at most. No lock is given
while someone edits the file in osada's office.

## Supported

PROPFIND (depth 0 and 1), GET (a folder as a page), PUT, DELETE, MKCOL, COPY, MOVE (also between
places, within storage limits), PROPPATCH (modification times), LOCK and UNLOCK.
