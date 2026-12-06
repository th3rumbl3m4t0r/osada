# External storage (SFTP)

Your own SFTP servers can be places in files, beside your home, seen only by you.

## Adding one

**settings → external storage (sftp) → add sftp storage**: a name, the host and port, the login
(a password or a private key) and the folder. osada pins the server's **host key** the first time
it connects and refuses a server that later shows another one.

The storage then appears under **storage** in the places. Files there open, edit, move and share
like any others: osada reads and writes them on the server as you, each time.

## What is different there

- the [search](/using/search) does not look into SFTP storage;
- sizes and limits are the server's, not osada's;
- osada's nightly backup does not copy it.

Administrators have SFTP and S3 storage of their own for the cluster (backups, storage for nodes):
see [files and storage](/admin/files).
