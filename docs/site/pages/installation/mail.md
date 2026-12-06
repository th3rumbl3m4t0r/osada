# Mail

Mail is [Stalwart](https://stalw.art) 0.16, on one node the internet reaches on TCP 25, 465, 587,
993 and 443 (an edge). On that machine:

```
dnf install -y osada-mail        # Debian, Ubuntu: apt-get install -y osada-mail
osada-setup mail --firewall
```

## What it sets up

- Stalwart in `/opt/stalwart`, service `stalwart`. Its recovery administrator is in
  `/opt/stalwart/etc/stalwart.env`. Its web listeners are on 127.0.0.1 (8080, 8443); the edge has
  443 and passes the TLS of `mail.<domain>` on to it;
- the **domain**: the instance's name, or `--domain example.org`;
- the server's name: `mail.<domain>`, or `--host`;
- DKIM with Stalwart's keys, which it rotates;
- Let's Encrypt for the server's name (tls-alpn-01 through the edge);
- the **webmail** (maildot) at `https://mail.<domain>/maildot/`, signing in through osada
  (Stalwart's OIDC directory; the client `maildot` appears in admin → sign-in for apps). Mail apps
  (IMAP, SMTP, CalDAV, CardDAV) then use **app passwords**, which each person makes and revokes on
  their account page ("mail programs"). `--no-oidc` keeps Stalwart's own passwords instead;
- the **mail instance** in the cluster (admin → mail), with this node's credential for Stalwart;
- the **DNS records** to publish: A/AAAA of `mail.<domain>`, MX, SPF, DKIM, DMARC and the apps' SRV
  records. They are printed and kept in `/opt/stalwart/etc/dns-records.txt`.

::: important Reverse DNS
Set the reverse DNS (PTR) of the machine's addresses to `mail.<domain>` at your provider. Many
providers block port 25 until asked: check yours.
:::

## Then, in admin → mail

1. **new mailboxes**: the address a new mailbox gets (`{user}` is the account's name, such as
   `{user}@example.org`, or `{user}@{user}.mail.example.org` for a domain each), whether osada
   makes a domain Stalwart lacks (the mailbox becomes its catch-all), the default size, and
   whether every new account gets a mailbox.
2. **mailboxes**: osada keeps the mailboxes, and Stalwart is made to match within a minute (or at
   once with "sync now"). See [mail administration](/admin/mail).

## An existing Stalwart

An existing Stalwart works as well. Put an API key of it (or `Basic <base64 of user:password>`)
in `<node folder>/mail/stalwart.auth`, owned by the node's account, mode 0600. A script that made
Stalwart's accounts before (a sync timer, say) should be stopped once the mailboxes are adopted:
osada does that now.

Several Stalwarts can serve one cluster: each OU's mailboxes are on one mail instance.
