# Mail

When the instance has mail, every account can have a **mailbox** on the mail server
([Stalwart](https://stalw.art)), which the administrators manage in osada.

## The webmail

**mail** (on the start page, and in the menu) opens **maildot**, the webmail, inside osada's own
page at `/mail`. It signs you in with your osada account by itself: no second password. maildot has
your mail, its folders and its rules (as cards); **open in a new tab** at the top right shows it
alone, still at osada's address.

maildot speaks to the mail server through osada, so your browser only ever talks to osada (the same
name as your files). Signing out of osada signs the webmail out too.

The webmail looks like the rest of osada: in the **modern** look (or a theme built on it) it has
the same colours, font, soft corners and cards, night or day as osada is; in **x11** it is maildot's
own x11 look. Change the look, night / day or the accent in osada and the webmail changes with it
at once, without reloading ([the look and themes](/using/themes)).

Your OpenPGP keys are on the webmail's **keys** page: paste a key or add one **from a file…**. A
private key is locked by its passphrase until you unlock it there; a wrong passphrase turns the
field red and says so, and the key stays locked.

An osada without the webmail's files (the package has them) opens the mail server's own webmail
in a tab instead, at `https://mail.<domain>/maildot/`.

## Your addresses

Your mailbox has an address the administrators chose (such as `name@example.org`), and may have
others. Your **UPN** (`name@<UPN domain>`) is an address of your mailbox too.

## Mail programs

Thunderbird, the phone's mail app, a calendar or contacts app (IMAP, SMTP, CalDAV, CardDAV) sign in
with an **app password**, never your osada password. Make one for each program on your account page,
in the **mail programs** window. Each can be removed on its own, which signs that program out.

**maildot** is also a desktop app (GTK 4, for Linux and FreeBSD) made for the same mail server: mail
over JMAP with push, every message kept on the computer and searched there, OpenPGP built in, filters
as plain rules, calendars. Install it from osada's [repository](/installation/packages)
(`dnf install maildot` on EL 10 and Fedora 44, `pkg install maildot` on FreeBSD 15) and sign it in
with an app password. Its source is [jmaildot](https://github.com/th3rumbl3m4t0r/jmaildot).

## Mail that osada sends for you

osada sends some mail from your mailbox when you ask it to: a public link mailed to an address from
the share window, or a link to a file for someone who has no account here.
