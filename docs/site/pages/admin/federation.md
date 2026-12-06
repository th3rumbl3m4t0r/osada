# Federation

Instances federate to **share files across**: people of one instance find people of another by their
**UPN** in the share window and share with them, **view only**.

## UPNs

Every account is also `<name>@<UPN domain>`. The UPN domain is the instance's name unless set in
admin → federation. A UPN is how people of other instances find someone, and it is an address of
their mailbox too.

## Closed or open

Admin → **federation**:

- **closed** (the default): only the instances listed there. Each side adds the other;
- **open federation** (the switch there): every osada instance, except those on the **blocklist**
  that then shows instead of the list. Blocking a name blocks its subdomains too.

Either way, an instance is only believed for UPNs of its own name or a domain above it.

The table shows each instance, its people (`name@<its domain>`) and its state.

## How it works

Instances find each other at `https://<instance>/.well-known/osada-federation`. A public yes or no
lookup answers whether a single address exists; everything else is signed requests between the
instances. The protocol is described in [the federation protocol](/dev/federation).

## What classification does

Files classified **confidential** never go to another instance: they cannot be shared with people
there, and a share made before stops at once. **Restricted** files may be shared with named people of
other instances. See [classification](/using/classification).
