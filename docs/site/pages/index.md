# osada documentation

**osada** is self-hosted files, a wiki, sign-in and groupware for a household or an
organisation, in one program written in Rust. It runs on one machine, or spread over several: a
**first node** that keeps the data, at home or anywhere, and **edges** with public addresses
that answer https and relay to it over QUIC.

This wiki covers all of osada, from the first `dnf install` to its finer settings. It is
for the people who use osada and for those who run it. The menu on the left lists every page. The search box finds any word in
them.

::: tip Where to start
- **New to osada?** Read the [introduction](/introduction), then [install it](/installation/).
  On one machine with a name in the DNS, it takes about ten minutes.
- **You have an account somewhere?** Start with [signing in](/using/signing-in) and
  [your files](/using/files).
- **You run osada?** [The admin page](/admin/) and [the command line](/admin/command-line).
:::

## What is in it

| | |
|---|---|
| **Files** | folders per person and per group, upload, folders' sizes, storage limits, earlier versions from the nightly backup, pictures in one grid, previews of nearly every format |
| **The office** | LibreOffice in the browser (WebAssembly) for documents, spreadsheets, presentations and drawings, with Basic and VBA; it saves by itself and takes in what others save; live cells in spreadsheets |
| **Sharing** | with people and groups (read only or can edit), with everyone on the instance, with people of other osada instances (federation), by public links |
| **Classification** | *for internal use*, *restricted*, *confidential*: what a file may be shared with, enforced on every use and logged |
| **Search** | every file a person may open, by name, by the words in it (office files' text included) or by a regular expression |
| **Wiki** | articles in several languages, history, references between them, family trees |
| **Chat** | rooms and direct messages, live, with pictures and files |
| **Mail, calendar, contacts** | through [Stalwart](https://stalw.art): mailboxes osada keeps, the webmail, calendars with availability and status, contacts |
| **Sign-in** | accounts, groups, organisational units, roles; TOTP and security keys; an OpenID Connect provider for other programs |
| **Desktop app** | your files on the computer: opened in its programs and saved back, office files in osada's office, WebDAV, synced folders |
| **Running it** | a cluster of nodes with replicated logs, edges that cache, certificates by themselves, sites (static and containers), backups of the whole cluster, logs with a query language, rules and bans |

## The pages

::: toctree
:::
