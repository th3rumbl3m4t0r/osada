# Backups

Admin → files → **backups** lists every backup: kind, name, **backup of what**, where it goes, and
its state. **add a backup** asks the kind.

## The nightly backup

The nightly backup is meant to **rebuild the whole cluster** from one snapshot. It goes to an SFTP
storage (admin → files → other storage), at a time of your choice, and copies what you tick:

| part | what |
|---|---|
| files | every user's files, group folders, files of removed users |
| wiki | the wiki and its pictures |
| database and settings | the files database (`shelf.db`, copied with `VACUUM INTO` while osada runs), `secret.key`, the service unit and its environment, the program |
| every node's data | each node's store (cluster log, directory, sign-in, chat, settings), keys, certificates, static sites, its unit and its program |
| mail | Stalwart's data, settings and program, where it runs |

osada keeps serving while it runs. A file is read whole, never half-written. Several nightly
backups may exist, one per storage; they run one at a time.

### Snapshots

Every run writes a complete snapshot folder named by its time, with a `manifest.json` (size,
modification time and sha256 of every file). A file whose content a kept snapshot already has is
**hard-linked** instead of sent, so each distinct content is stored once. Three snapshots are kept:
the newest, one from the week before it, and one from one to four weeks before it. These are what
people see as **versions** of their files.

`RESTORE.md`, next to the snapshots, explains how to rebuild the cluster from them (the first
node, the other nodes, mail) and which snapshots there are.

### Mail

For mail, the mail node takes a consistent copy of Stalwart's database: Stalwart stops for about a
second and a half while the files are hard-linked and copied, and starts again.

### A run

A nightly backup's card has **test**, **run now** and its runs: started, how long, the result (ok,
incomplete, failed), files sent, size, files linked and a message. A node or mail that could not be
reached makes the run *incomplete*, saying what is missing.

## The live backup

A **live backup** copies files, group folders and the wiki every minute: what is new or changed
since the last pass goes to the target (an SFTP storage), and what is gone is removed there. It is a
copy of now, not of the past: the nightly backup keeps the past.

## What is not backed up

People's own SFTP storage, caches, and the logs.
