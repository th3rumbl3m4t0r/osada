# Files and storage

Admin → **files** is where files are kept, how much each may use, and the backups.

## Where files are

Files of an OU are kept by the nodes node control gives them to (roles `store` and `blob`). The
table lists every place: each node and each **other storage**, the roles it has for files, which
OUs' files it keeps, what it holds, its space, and whether the nightly backup covers it. A home
or a group folder can be **moved** to another place, as a job.

Links (symbolic links) on the disk are followed only while they stay inside the person's own home or
the storage's folder. To put a folder from elsewhere on the machine into a home with a link, name
that folder in osada's environment file and restart it; several are separated by `:`

```
OSADA_LINKS_TO=/srv/media:/srv/archive
```

## Other storage

Storage outside the cluster, for the cluster: **SFTP** servers and **S3** buckets, each with a
name, where it is, its secret (a password or a private key, write-only: never shown again) and,
for SFTP, the server's **pinned host key** (test it to pin it). Nightly backups go to such storage.

These are the administrators'. Each person's own SFTP servers are in their settings
([external storage](/using/external-storage)).

## Storage groups

Nodes bound into a **storage group** keep files together:

- **mirror**: every node a whole copy (RAID 1);
- **parity**: *k* data and *m* parity pieces per stripe (Reed-Solomon). With three nodes, 2 + 1:
  4 TB of 3 × 2 TB, and any one node may die.

Content is cut into chunks addressed by their hash and **sealed** at rest. Each stripe's pieces
are on different nodes; a lost node's pieces are rebuilt onto the others or a new one (a job). The
files of an OU, or one folder, are placed on a group; what is stored where is shown per node, per OU
and per folder.

For disaster recovery, `osada pieces-open` rebuilds a file from folders of pieces alone, with no
node running (see [the command line](/admin/command-line)).

## Storage limits

Each account, and each group folder, can have a **storage limit** (users table: *storage limit*,
*used*). Accounts close to their limit show in the warning colour. People see their use in files.
A group folder has its OU's storage limit (admin → OUs), counted over everything in the folder,
whoever wrote it; a member's own home is counted apart. No limit on the OU: no limit on the folder.

## Group folders

A group folder belongs to a group, not a person: its members read and write it. It sits in the
group's OU and is kept where that OU's files are. Its limit is set here, and the nightly backup
includes it.
Its limit is its OU's storage limit (above).

## The search index

Every files node keeps a search index of what it holds (`<data>/search.db`), updated as files change
and checked every 15 minutes. osada reads PDFs' text itself, each in a short-lived process of its
own (`osada pdf-text`, at most 30 s and 1 GiB per file), and falls back to `pdftotext` when it is
installed. See
[search](/using/search).
