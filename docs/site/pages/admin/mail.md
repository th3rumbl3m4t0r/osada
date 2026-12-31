# Mail administration

Admin → **mail** manages the mail instances (Stalwart servers), their domains and the mailboxes.
Setting up a mail server: [installation → mail](/installation/mail).

## Mail instances

A cluster can have several Stalwarts; each OU's mailboxes are on one of them. Each instance shows
its node, its state and its domains. Access to an instance decides who has a mailbox there.

## New mailboxes

- the **address** a new mailbox gets: `{user}` is the account's name, such as `{user}@example.org`,
  or `{user}@{user}.mail.example.org` for a domain each;
- whether osada makes a domain Stalwart lacks (its mailbox becomes the domain's catch-all);
- the default **size**;
- whether **every new account** gets a mailbox.

## Mailboxes

osada keeps the mailboxes, and Stalwart is made to match within a minute, or at once with **sync
now**. **new mailbox**, or **make one** on a user's card, makes one. A click on a mailbox:

- change its **address**: the account is renamed in Stalwart and its mail stays;
- its **other addresses**, one a line. `*@domain` makes it that domain's **catch-all**: mail to
  every address of the domain nobody has comes to it, and it can send as any of them (see below);
- its **size**;
- turn it **off**;
- **remove** it, keeping Stalwart's account, or with its mail (type the address to confirm).

Accounts Stalwart already had show as **Stalwart only** until adopted: on a user's card, or
**adopt** for those the page can match to a user. Adopting changes nothing in Stalwart; osada takes
their other addresses and catch-alls from it first.

### Sending as a catch-all

Write from `anything@domain` in the webmail or a mail program: the message goes out as that address and
is signed for its domain, so it passes a DMARC policy of reject. An address that belongs to another
mailbox stays that mailbox's alone.

osada does it with a sub-addressing rule on the domain in Stalwart (1.2.3 or later), which counts every
free address as the mailbox's own address in that domain. A mailbox that has none there is given one,
named as its address (`anna@domain`, or `anna-2@domain` when somebody has that). A sub-addressing
rule you set yourself in Stalwart, or sub-addressing turned off there, is left as it is; then only the
mailbox's own addresses can be sent from. The rule goes when the catch-all does.

## The mail server's settings

**mail server** shows the settings every mail server has (so they stay when Stalwart changes), read
from Stalwart and saved there as soon as one changes:

| setting | what it does |
|---|---|
| spam filter | off: no message is scored or sent to junk |
| to junk from | a message scoring this or more goes to the junk folder |
| refused from, thrown away from | refused at the door, or accepted and dropped unseen (0: never) |
| trusted | never junk: senders in one's contacts, replies to one's own mail |
| greylisting | a stranger's first message is turned back for this many minutes (empty: off) |
| SPF, DKIM, DMARC, ARC | checks of mail coming in on port 25: **strict** refuses what fails, **relaxed** lets the spam filter weigh it, **off** |
| largest message, recipients | the most a message may be, and have |
| trash emptied after | days a message stays in the trash (empty: never) |
| IMAP plain-text sign-in | signing in without TLS; off is safer |

A setting changed in Stalwart's own administration in a way osada can't show (a rule per domain,
say) reads **custom (kept)** and osada leaves it alone. Signing outgoing mail (DKIM keys) stays in
Stalwart.

**Blocked addresses** lists the addresses Stalwart blocks, by itself (port scans, failed sign-ins)
or by hand, with why and until when. **unblock** lets one in again; **block** takes an IP address or
a network such as `203.0.113.0/24`.

Reading needs the right to read the directory; changes need cluster management and are in the
audit log as `mail_changed`. The mail node must run osada 0.3.27 or later.

## Mail logs

Stalwart's own logs can join the cluster's (admin → mail → **mail logs**), each optional:

| level | what | dataset |
|---|---|---|
| basic | sign-ins, failed ones, bans, changes in Stalwart's administration | `mail_auth` |
| mail | every message's way from its session through the queue to the mailbox, joined by the session | `mail_msg` |
| trace | which mailboxes and messages each session reads, flags, moves or deletes | `mail_access` |

They are kept for the days set. Stalwart posts them signed to the mail node; passwords and the mail
itself are never in them. Query them like the others ([query](/admin/query)).

## Sign-in for the webmail

The webmail (maildot) and Stalwart sign people in through osada: the OIDC client `maildot` in admin →
apps. Mail programs use app passwords that each person makes on their account page.

## The webmail inside osada

osada serves maildot itself at `/mail` (from the package's `/usr/share/osada/maildot-webmail-*.zip`,
or the zip `OSADA_MAILDOT_ZIP` names) and passes its JMAP on to the mail instance: people never need
the mail server's name in their browser. osada takes a webmail request only with both the person's
osada session and the token maildot got from osada for them, then speaks to Stalwart with a short
token of its own for that person (the same way osada sends mail for people). Who may use it is as
before: access to the mail instance. Stalwart sees osada's address, not the person's; an account's
allowed networks in osada apply.

Without the zip, **mail** opens Stalwart's own webmail at `https://<mail host>/maildot/` as before.
