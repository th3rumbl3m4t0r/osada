# First steps after the install

Signed in as `admin` on a new instance, these are the usual first steps.

## 1. Secure the administrator

- **your account** (your name at the top right): a new password, then an authenticator app (TOTP)
  or a security key. The account page lists where you are signed in.
- Keep a way back in: on the first node, `osada rescue` prints a new password for an account (see
  [the command line](/admin/command-line)).

## 2. Make the accounts

Admin → **users**: a new user, their OU, their groups. New accounts may sign in from anywhere. An
account's **outside networks** (CIDR blocks or AS numbers) limit where it may be used from through
an edge. See [IdP: people and rules](/admin/idp).

Groups get **group folders**: a place in files that every member reads and writes.

## 3. Decide what is logged

Admin → **logs** → log settings: how much of the http, files and actions logs to keep, and for
how long. Opens of *restricted* and *confidential* files are logged whatever the level, unless you
turn that off. See [logs](/admin/logs).

## 4. Backups

Admin → **files** → backups → add a backup: a **nightly backup** of the whole cluster (files, wiki,
database and settings, every node's data, mail) to an SFTP storage. See [backups](/admin/backups).

## 5. Mail, if you want it

Install `osada-mail` on the node the internet reaches on the mail ports and run `osada-setup mail`.
See [mail](/installation/mail).

## 6. The office

Word, Excel and PowerPoint files open in WordCraft, GridCraft and DeckCraft: the package `osada-office`
on the node that has the files brings them (dnf installs it with osada; about 40 MB).

For the other formats, LibreOffice in the browser is a site of its own, of about 380 MB, marked `office`.
The packages do not bring it yet: `deploy/zetaoffice-site.sh` from osada's sources fills its
folder, then the site is added in admin → web (see [the office site](/admin/web#the-office-site)).
Without it, documents still open in osada's own viewers, and texts, Markdown, CSV and rich text in
osada's own editors.

## 7. Tell the people

Give them the address. They change their password on the account page, and may install the
[desktop app](/desktop/) and the [Android app](/phone). The [using osada](/using/signing-in) pages
are written for them.
