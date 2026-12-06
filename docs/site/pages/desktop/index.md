# The desktop app

**osada desktop** (`osada-desktop`) is osada in a window of its own on a Linux computer, together
with osada's office for files on that computer. It is made for the people rather than the
servers, and is packaged for Rocky Linux, AlmaLinux and RHEL 9 and 10.

## Installing it

```
sudo curl -fsSLo /etc/yum.repos.d/osada.repo https://repo.th3rumbl3.com/osada.repo
sudo dnf install -y osada-desktop
```

It is in the menu as **osada desktop**, or `osada-desktop FILE` from a terminal. Updates come with
`dnf update`, within the hour of a release.

## Signing in and pairing

At the first start it asks for your osada's address and you sign in as in the browser. The app
then **pairs itself**: it makes a desktop password named "osada desktop on <computer>" for
itself. That password is sealed with the system's keyring; without a keyring it is only encoded,
in `~/.config/osada/config.json` (mode 0600). It is not your osada password, and you can remove
it in osada's **settings → desktop app and WebDAV** at any time, which unpairs that computer.

## Opening files

In the app's files list, a click on a file **reads** it, and **edit** changes it:

- **open** (a click): an office file opens in osada's office **read only**, in a window of its own
  that fills the screen, with its edit switch. Another file opens as a read-only copy in the
  program set for it. Nothing is locked.
- **edit**: the file opens to be changed. In osada's office, others who have it open see your
  changes and you see theirs. In a program on the computer, the app **locks** the file on the
  server, keeps a working copy, and sends every save up at once. The lock is refreshed every 4
  minutes and released when the program ends.
- **right click** on a file: every way to open it on this computer (osada's office or page, each
  program for its type, as the system does, open with…) and the list's own actions (open, edit,
  download, rename, move, share, versions, delete). On the empty part of the list: new….

What opens a file is set **per type and per file**: in osada, in a specific program, or as the
system does (`xdg-mime`), or **ask each time**. The **open with** window remembers your choice for this time only, for
this file, or for the type. Nothing set: office files open in osada's office, the rest as the
system does.

## When someone else has the file

osada's pages show a 🔒 with who has the file open and where. When you open a file that someone
else holds (a lock, or they are editing it in osada's office), the app asks:

- **Open read only**;
- **Open a copy**;
- **Join them in osada** (office files): edit together in osada's office;
- **Cancel**.

If both of you saved anyway, the other save becomes `<name> (<user>'s copy, <date>)` beside the
file, so nothing is lost.

## The office on the computer

The app carries LibreOffice's WebAssembly files itself, so osada's office starts without
downloading them. A file on the computer opens in the same office (`osada-desktop FILE`)
and saves by itself. Basic and VBA macros run when you say
so.

## osada in GNOME Files

In the app's settings, **osada in Files** mounts your osada over WebDAV
(`gio mount davs://<you>@<host>/dav/`) and adds a bookmark. Files opened through that mount are
locked only if the program that opens them asks for a WebDAV lock. See [WebDAV](/using/webdav).

## Which version

The osada menu's first item is **osada desktop <version>**. It opens a box with the app's version,
your osada's version and who is signed in, the office files' version, Electron and Chromium.

## Settings

The app's settings: the server, the pairing, the table of file types and what opens them, the
choices made for single files, osada in Files, and starting with the computer (in the background).

::: note Not yet
A two-way sync folder is not part of the app yet. KDE and programs other than LibreOffice have
been tried less than GNOME.
:::
