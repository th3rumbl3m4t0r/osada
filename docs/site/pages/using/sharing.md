# Sharing

![Sharing a folder](/img/share.png)

**share** (a file or folder selected) opens the share window. One search box, **a name, or
anyone**, finds people in this order:

1. **on this server**: people and groups of this instance, by name;
2. **federated instances**: people of other osada instances, by their UPN (`name@their.domain`);
3. **public e-mail**: an address of nobody here. They get a link to open it, **view only**, mailed
   from your mailbox.

For each person or group you choose **view only** or **can edit** (can change, add and delete).
What you share shows up in their **shared with me**. **stop** ends a share at once.

## People of other instances

Instances that [federate](/admin/federation) share files across. You find a person there by
their UPN; they open what you share **view only**, through their own instance. If their instance
does not answer, the window says so.

## Groups

Sharing with a group shares with every member, present and future. A **group folder** is shared
by its nature: every member of the group reads and writes it.

## Everyone on this instance

**share with everyone** gives a file or folder to every account of this instance (never other
instances), read only or so that everyone can edit. See [shared with everyone](/using/everyone).

## Public links

A **public link** works for anybody who has it, without an account. See
[public links](/using/links).

## API keys for a folder

At the bottom of a folder's share window, **API keys** give a program access to **this folder and
what is in it, nothing else**: read only or read and write. Keys are for folders in your home and
your SFTP storage, not in group folders or what is shared with you. The key is shown once; osada keeps only
a hash of it. The program sends it as `Authorization: Bearer <key>` (see
[the files API](/dev/api)). Removing a key stops it at once.

## What classification allows

A file's or folder's [classification](/using/classification) limits how it may be shared. The
share window says so at the top and disables what is not allowed:

| level | people here | people of other instances | everyone here | public links, e-mail links |
|---|---|---|---|---|
| none | ✓ | ✓ | ✓ | ✓ |
| for internal use | ✓ | ✓ | ✓ | – |
| restricted | ✓ | ✓ | – | – |
| confidential | ✓ | – | – | – |

## What others shared with you

**shared** (on the start page and in the header) lists what others share with you, and with
everyone here, each in a window of its own. The same appear in files under **shared with me**.

What was shared with you, or with everyone here, ends with you: you cannot share it on, make a
public link to it or an API key for it (copy it into your home for that). A group folder is
different: every member shares from it as from their own home, with people, groups, other
instances and public links.
