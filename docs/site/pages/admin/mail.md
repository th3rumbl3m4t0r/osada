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
- its **other addresses**, one a line. `*@domain` makes it that domain's **catch-all**;
- its **size**;
- turn it **off**;
- **remove** it, keeping Stalwart's account, or with its mail (type the address to confirm).

Accounts Stalwart already had show as **Stalwart only** until adopted: on a user's card, or
**adopt** for those the page can match to a user. Adopting changes nothing in Stalwart; osada takes
their other addresses and catch-alls from it first.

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
