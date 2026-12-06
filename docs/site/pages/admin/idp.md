# IdP: people, OUs and sign-in

Admin → **idp** is the directory and how people sign in. Admin → **users** lists the accounts.

## The OU tree

The organisation is a tree of **organisational units** (OUs), addressed by their path, such as
`/EMEA/DE`. A new cluster starts with `users`, `web` (where new sites go) and `services` under the
organisation. Every account, group, site and group folder sits in one OU, and the OU decides:

- where its data is kept (which nodes are the authority for its files, mail and so on);
- which `idp` nodes keep its **secrets** (passwords, keys) and alone sign its tokens. Sign-in
  through any other node is passed on to one of them;
- its **sign-in rule**: a second factor required or not; **tier 0** (off unless turned on), whose
  accounts must sign in with a security key or passkey (FIDO2), TOTP not counting;
- who administers it (roles over the OU, see [the admin page](/admin/#roles)).

## Accounts

**users** → a new user: name, OU, groups, a first password. Each account also has a **UPN**,
`name@<UPN domain>`, which is its name across instances and an address of its mailbox.

A user's card:

- state: active or **disabled** (locked);
- OU and groups;
- **factors**: which second factors it has (TOTP, security keys) and how long each has been
  unchanged; **reset** them (the person sets them up again at the next sign-in);
- a new password;
- storage limit and use;
- **outside networks**: where the account may be used from through an edge, as CIDR blocks or AS
  numbers. **Empty means from anywhere**, which is how new accounts start;
- its sessions, each with its **chain** (everything the session did, see [query](/admin/query)).

The users table can be queried in admin → query like any log.

## Groups

Groups hold accounts. A group can be given roles over an OU (a function, such as
"the IT team"), access to module instances and programs, shares, and a **group folder** that its
members read and write.

## Bans

Repeated failed sign-ins get the address banned on every edge: the rules `osada-login` and
`osada-scan` in admin → logs → rules. See [logs](/admin/logs).

## A lost administrator

On the first node:

```
runuser -u osada -- env $(grep -v '^#' /etc/osada/osada.env | xargs) osada rescue <name> --admin
```

prints a new password for `<name>` and makes it an administrator over the whole organisation;
`--create` makes the account first.
