# Mail

Mail is [Stalwart](https://stalw.art) 1.3, on one node the internet reaches on TCP 25, 465, 587,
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
in `<node folder>/mail/stalwart.auth`, owned by the node's account, mode 0600. On Stalwart 1.x,
turn on `allowDirectoryQueries` in its sharing settings (`x:Sharing`) for sharing calendars
(osada-setup mail does). A script that made
Stalwart's accounts before (a sync timer, say) should be stopped once the mailboxes are adopted:
osada does that now.

Several Stalwarts can serve one cluster: each OU's mailboxes are on one mail instance.

## Stalwart 0.16 to 1.x

New installations get Stalwart 1.3. Stalwart 1.x does not read a 0.16 store and nothing converts
it in place, so the `stalwart` package (1.3.1 and later) does not replace a 0.16 that still has
its data: the upgrade stops with a message and 0.16 keeps running. Move the data with Stalwart's
[stalwart-migrate](https://github.com/stalwartlabs/stalwart-migrate) (1.1.0 moved osada's own
mail server), as root on the mail node.

1. Get it (`stalwart-migrate-x86_64-unknown-linux-gnu.tar.xz` of its releases, with its
   `.sha256`) into `/opt/stalwart-migrate`. Name the new store in
   `/opt/stalwart/etc/config-v1.json`, `{"@type":"RocksDb","path":"/opt/stalwart/data-v1"}`
   (owned by `stalwart`), and make its state folder (its `answers.toml` holds secrets in clear):

   ```
   install -d -o stalwart -g stalwart -m 700 /opt/stalwart/migrate-state
   ```

2. Answer its questions about the 0.16 settings (`--non-interactive` afterwards says whether any
   are left):

   ```
   M=/opt/stalwart-migrate/stalwart-migrate; S=/opt/stalwart/migrate-state
   A="--source /opt/stalwart/etc/config.json --state $S"
   runuser -u stalwart -- $M prepare $A
   ```

3. Copy while 0.16 serves, as often as you like (each run copies what changed since):

   ```
   runuser -u stalwart -- $M run $A --target /opt/stalwart/etc/config-v1.json
   ```

4. The switch (mail is down for a minute or less): stop 0.16, copy the rest (it verifies the
   copy), make `config.json` name the new store, and upgrade:

   ```
   systemctl stop stalwart
   runuser -u stalwart -- $M run --final --yes $A --target /opt/stalwart/etc/config-v1.json
   cd /opt/stalwart/etc && mv config.json config-0.16.json && cp -p config-v1.json config.json
   touch /opt/stalwart/etc/v1-ready
   dnf upgrade -y stalwart        # Debian, Ubuntu: apt-get install --only-upgrade stalwart
   systemctl start stalwart
   ```

   `/opt/stalwart/data` (the 0.16 store) stays as it was. Going back before new mail came:
   stop Stalwart, put `config-0.16.json` back as `config.json`, and install the 0.16 package again
   (`dnf downgrade stalwart-0.16.27`). Later, `stalwart-migrate rollback` copies the 1.x store
   into a new 0.16 one.

5. Then: a webmail bundle of your own needs a `stalwart-app.json` in its zip
   (`{"id":"maildot","version":"0.4.2","minServerVersion":"1.0.0"}`; osada-setup's has it).
   Whoever signed in through osada (the webmail, apps) signs in again, and CalDAV/CardDAV
   programs may sync anew. The nightly mail snapshot (`deploy/production/stalwart-snapshot.sh`)
   follows the unit's program and store from osada 0.3.39: install it again if it is older.

6. When all is well: remove the 0.16 store (`/opt/stalwart/data`'s files), `config-0.16.json`
   and `/opt/stalwart/migrate-state`, and the `STALWART_RECOVERY_ADMIN` line of `stalwart.env` if
   you do not want a recovery administrator.
