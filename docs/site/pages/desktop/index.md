# The desktop app

**osada desktop** (`osada-desktop`) is your osada's files on a Linux or FreeBSD computer. Since
0.3 it is a GTK 4 app written in Rust, with no web engine of its own. A file opens in a program
on the computer, locked in osada while it is open, and every save goes back up at once. Word,
Excel and PowerPoint files open in **osada's office in windows of its own**, live with everyone who
has them open; the other office files open in it in the browser. It is packaged for
Rocky Linux, AlmaLinux and RHEL 10, Fedora 44 and FreeBSD 15. EL 9 keeps 0.2.5 (below).

## Installing it

```
sudo curl -fsSLo /etc/yum.repos.d/osada.repo https://repo.th3rumbl3.com/osada.repo
sudo dnf install -y osada-desktop
```

On Fedora, the repository file is `osada-fedora.repo`. The app is in the menu as **osada**.
Updates come with `dnf update`. osada's office on the computer is
a package of its own (about 200 MB), which `osada-desktop` recommends:

```
sudo dnf install -y osada-craft
```

What opens in the browser opens in your **default browser**: Firefox,
Chromium, Chrome, Edge and the like run it; WebKit browsers (GNOME Web) cannot, and if yours is one
the settings say so and take another browser's command.

## FreeBSD

On FreeBSD 15 (amd64) it comes from osada's own pkg repository, with **maildot** (the mail app)
and [osada-sync](/using/sync). GTK and the rest come from FreeBSD's repository. As root:

```
mkdir -p /usr/local/etc/pkg/keys /usr/local/etc/pkg/repos
fetch -o /usr/local/etc/pkg/keys/osada.pub https://repo.th3rumbl3.com/freebsd/osada.pub
fetch -o /usr/local/etc/pkg/repos/osada.conf https://repo.th3rumbl3.com/freebsd/osada.conf
pkg update
pkg install osada-desktop maildot osada-sync
```

pkg does not take GPG keys, so this repository's catalogue is signed with an RSA key of its own,
`osada.pub`. Its sha256 is on [the repository's page](https://repo.th3rumbl3.com/). Since 0.3 the
app no longer needs Electron, whose FreeBSD port is deprecated.

## Signing in and pairing

At the first start the settings ask for your osada's address, your name and your password. The
app then **pairs itself**: it makes a WebDAV password named "osada desktop on <computer>" and
keeps only that one. It goes in the system's keyring (Secret Service, through `secret-tool`);
without a keyring it goes in `~/.config/osada-desktop/password` (mode 0600). It is not your osada
password, and you can remove it in osada's **settings → desktop app and WebDAV** at any time,
which unpairs that computer. A WebDAV password made there can be pasted in instead.

## The files window

It shows osada's places (your home, groups, what is shared with you) and their folders:

- **double click**: a folder opens; a file opens the way set for it (below).
- **right click** on a file:
  - osada's office (office files), and the same in the browser;
  - each program for its type;
  - **read only**;
  - **always open .<type> with…**;
  - download;
  - check out or in (only you write it for some days);
  - in the browser;
  - rename;
  - delete.
- **right click** where there is no file: the folder's menu (new folder, upload, refresh, the
  folder in the browser).
- **drop files** on the list, or **upload**, to send them up. A name already there gets
  ` (2)`. There is also **new folder**.

What opens a file is set **per type** (and per file). With nothing set, office files open in
osada's office, and the rest open in the system's program for them. The settings list what is
set, with **forget**.

## osada's office on the computer

With **osada-craft** installed, `.docx`, `.xlsx` and `.pptx` open in **WordCraft**, **GridCraft** and
**DeckCraft**: native programs, no web engine and no WebAssembly. The document is the live one: the
others, in browsers or in windows like yours, see what you write as you write it, and you what they
write. There is no copy of the file to send back, and nothing is locked. See [the
office](/using/office) for working together, without a connection, and checking out.

- It **saves by itself**. Closing the window waits until osada has everything.
- **Without a connection** your own files go on; what osada does not have yet is kept in
  `~/.local/share/osada-desktop/craft/`, shown in the open files, and goes up when you open the file
  again with a connection.
- The apps go with osada's version. After an update of the server, until `osada-craft` is updated too,
  documents open in the browser, and osada desktop says why.
- A WordCraft, GridCraft or DeckCraft of your own on the computer is not touched: these have settings
  of their own (`~/.config/osada-desktop/craft/`).
- **settings → osada's office** turns it off: then the browser opens them.

## Files in a program on the computer

When a file opens in a program on the computer, the app **locks** it in osada and gives the
program a copy of it in `~/.local/share/osada-desktop/open/`. Every save goes up at once. The lock
is refreshed every 4 minutes.

When the program is done with the file (it closes it, or LibreOffice's lock file goes), the last
save goes up and the lock ends. The copy is kept a week in `…/closed/`. A program that reads the
file and lets go cannot be watched. For such a program, press **done** in **open files** once you
have closed it there.

**Open files** in the files window lists what is open, and each item has:

- whether it is saved;
- **show** (the folder of the copy);
- **again**;
- **done**.

The app keeps running while files are open, even with no window. Its saves that could not go up
(no network) are tried again, also after a restart.

## When someone else has the file

osada's pages show a 🔒 with who has the file open and where. When you open a file that someone
else holds (a lock, or they are editing it in osada's office), the app asks:

- **Open read only**;
- **Open a copy**: a copy beside it (in your home when that folder is not yours to change),
  opened to edit;
- **Join them in osada** (office files nobody has locked): edit together in osada's office;
- **Cancel**.

If the lock was lost meanwhile and someone else saved, your save becomes
`<name> (<user>'s copy, <date>)` beside the file, and the app tells you. Nothing is lost.

## osada's office

Office files (odt, ods, odp, docx, xlsx, pptx and the rest) open in osada's office, in the
system's **default browser**. Everyone in the file at once sees each other's changes there. Another
browser can be named in the settings (its command: `firefox`, `chromium`…); WebKit browsers cannot
run the office.

## How it looks

The app paints itself as osada does, in either of osada's two looks:

- **x11**: one bar at the top (OSADA, your places as tags, open files, mail, settings, night or
  day), a monospace face, sharp corners;
- **modern**: a menu at the left with osada's icons (your places, open files, mail, settings,
  night or day), a quiet sans-serif, soft corners.

Each comes at **night** or by **day**, with osada's accent colour. By default the app follows your
account: the look and the night / day you chose in osada's settings (see
[The look and themes](/using/themes)). The app's settings can choose otherwise here: the look, night,
day or as the system (dark or light), and the accent. The **night / day** button switches at once.

## osada in GNOME Files

**osada in Files** in the settings mounts your osada over WebDAV
(`gio mount davs://<you>@<host>/dav/`) and adds a bookmark. Files opened through that mount are
locked only if the program that opens them asks for a WebDAV lock. See [WebDAV](/using/webdav).
**Start with the session** starts the app in the background at login: it mounts Files again
and watches the files left open.

## Mail and calendar

Mail and calendar are [maildot](/using/mail)'s, a GTK app of its own (`dnf install maildot`,
`pkg install maildot`). The settings and the menu open it.

## Synced folders

Folders kept the same on every computer (a KeePass database, say) are
[osada-sync](/using/sync)'s, a small program of its own beside the app (install it first:
`dnf install osada-sync`, `apt-get install osada-sync` or `pkg install osada-sync`). The settings'
**synced folders** part does what its commands do:

- **set up osada-sync for this osada**: signs osada-sync in with this computer's WebDAV password.
- a folder here (typed, or **choose…**) and where it goes in osada (`Home/<its name>` unless you
  say otherwise), then **sync it**: the first pass runs at once.
- each folder with its last pass, or its problem. **Stop syncing** deletes nothing.
- **keep syncing in the background** (Linux): the systemd user service, from the login on.
  On FreeBSD the settings show the two lines to run as root (rc.d), elsewhere what to run.
- **sync now**: one pass over every folder.

## From 0.2 (Electron)

Upgrading from 0.2 keeps these settings:

- the server and your name;
- what opens each type;
- osada in Files;
- the session's start.

**Sign in again**: Electron sealed 0.2's password, so 0.3 cannot read it. 0.2's office for files
on the computer is gone: they open in LibreOffice or any other program on the computer.

**EL 9** has GTK 4.12, older than the app needs. It keeps **0.2.5**, the Electron app with
osada's office built in, which gets no new features.

::: note
KDE and programs other than LibreOffice have been tried less than GNOME.
:::
