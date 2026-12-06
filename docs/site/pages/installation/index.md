# Installation

osada comes as signed packages for Rocky Linux, AlmaLinux, RHEL and CentOS Stream 9 and 10,
Fedora 44, Debian 12 and 13, and Ubuntu 22.04, 24.04 and 26.04. A tarball covers any other x86_64
Linux with systemd and glibc 2.34 or newer. Everything is at
[repo.th3rumbl3.com](https://repo.th3rumbl3.com/).

The short way, on one machine with a public address and a name in the DNS:

```
curl -fsSL -o /etc/yum.repos.d/osada.repo https://repo.th3rumbl3.com/osada.repo
dnf install -y osada
osada-setup first --edge --public-name osada.example.org --firewall
```

Point `osada.example.org` at the machine. Within a minute or two of DNS answering you can sign in
at `https://osada.example.org/` as `admin`.

The pages below go through every step and every way to set it up.

::: toctree
:::
