# Certificates and DNS

## Certificates

One node runs ACME (Let's Encrypt, http-01) for each certificate: its **issuer**, an edge whose
port 80 the names reach. The other edges get copies over their links and answer the challenges for
it too. The first node gets a copy as well, for its own https on the local network.

Admin → nodes → **certificates** lists them with their state: issued when, on how many nodes. Add
one there, or on the first node:

```
osada-setup cert --names osada.example.org,www.example.org [--issuer-node <edge>]
```

The issuer tries within a minute of a change. After a failure it tries again in an hour, or when
the certificate changes (its names, issuer or copies). Why it failed: `journalctl -u osada-node`
on the issuer, in Let's Encrypt's own words; `systemctl restart osada-node` there tries again at
once.

The **first name of the first certificate** is the instance's name: its address in links and
federation, its UPN domain, its sign-in issuer, and the header's `osada // <instance>`.

## Sites behind Cloudflare

A site's front can be `tls` (a certificate as above) or `cloudflare`: Cloudflare's addresses only,
the visitor taken from `CF-Connecting-IP`. Bans then apply to the visitor's address, never to
Cloudflare's.

## DNS

Admin → **dns** lists what every name needs and checks it:

- each public name: A and AAAA records pointing at **every** edge that answers it;
- each mail domain: MX, SPF, DKIM, DMARC, the mail apps' SRV records, and the A/AAAA of the mail
  host (as `osada-setup mail` printed them; they are also in `/opt/stalwart/etc/dns-records.txt`);
- what is missing or wrong, record by record.

**differs** is also what a second DMARC or SPF policy at a name shows: receivers then use neither.
Keep one `v=DMARC1` record at `_dmarc.<domain>` and one `v=spf1` at the domain.

osada does not change your DNS itself: set the records at your DNS provider.
