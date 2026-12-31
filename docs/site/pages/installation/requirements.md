# Before you start

## A machine

- x86_64, Linux with systemd. The packages are for EL 9 and 10 (Rocky, Alma, RHEL, CentOS
  Stream), Fedora 44, Debian 12 and 13, Ubuntu 22.04, 24.04 and 26.04. Elsewhere the tarball
  needs glibc 2.34 or newer.
- Memory and disk as your files need: osada itself is one program of a few tens of MB. The office's
  files are served as they are, nothing of it runs on the server: `osada-office` (about 170 MB on
  disk), and LibreOffice in WebAssembly from a site of about 380 MB.
- SELinux may stay **enforcing**. osada's services run unconfined (`unconfined_service_t`).
  Debian's and Ubuntu's AppArmor leaves osada alone.
- For sites with containers (admin → web): `podman` on the node that runs them
  (`dnf install podman`, `apt-get install podman`).

## A name

A **public name** for osada, such as `osada.example.org`, whose DNS you can set. The first name of
the first certificate becomes the **instance's name**. It is used as:

- the address in links and federation (`OSADA_PUBLIC_URL`);
- the UPN domain (`name@osada.example.org`), unless admin → federation sets another;
- the sign-in issuer for other programs (`OSADA_OIDC_ISSUER`);
- the header of every page: `osada // osada.example.org`.

A first node that only serves a local network can do without one. Use
`osada-setup first --http 0.0.0.0:80` for plain http on the LAN.

## Ports

| where | port | what |
|---|---|---|
| every edge | TCP 80, 443 | http (Let's Encrypt, redirects) and https |
| every node with links | UDP 7441 | the node links (QUIC) |
| the first node's machine, when it runs an edge too | UDP 7442 | the edge's link |
| the mail host | TCP 25, 465, 587, 993 | SMTP, submission, IMAP |

`osada-setup … --firewall` opens what a node needs in firewalld (Rocky's and Fedora's) or ufw
(Ubuntu's), whichever runs. With neither running it opens nothing.

::: warning Cloud firewalls
Providers often have a firewall of their own (security group, cloud firewall). Allow the same
ports there. `osada-setup` prints which ones. Many providers also block port 25 until asked.
:::

## Where nodes can be

Anywhere: VMs at a provider, machines on a local network, several on one network. osada does not
mind which is where; you decide what each does and name each as you like. A node joins with a
one-time token, and then:

- the first node dials it (`--at <its address>`). Nothing has to be forwarded on a router at home;
- or it dials the first node (`--peer`), when only that way is open;
- or it reaches only one other node, and joins through that one.
