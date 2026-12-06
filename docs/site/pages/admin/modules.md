# Modules and collections

## Modules

Everything osada does is a **module**: files, wiki, links, chat, calendar, contacts, mail, web, the
proxies. Modules run as **named instances** (`mail-eu`, `wiki-lab`): several of a kind may run in one
cluster, each on nodes of its own, under the nodes' rules for that kind.

Admin → **modules** lists the instances: their kind, where they run, and **who has access** (accounts
and groups). Access decides who sees an instance on the start page and may use it; for mail, who has
a mailbox there. **Mass updates** (access for many people at once, say) run as jobs, with their
progress on the page.

## Collections

The data of a module is kept in **collections**: one per account per module, plus shared ones (the
directory, a chat room, the wiki). Each collection is a **log** of hash-chained entries with one
**authority** (the node that takes its writes) and **replicas** that follow it. When the authority
cannot be reached, another node takes the writes as deferred writes and delivers them when it is
back.

Admin → **collections** lists them: the module, the authority, the replicas, how far each replica
is, the log's length. A planned **handover** moves the authority to another node without losing a
write; node control does it by itself when you change who keeps what.

## The modules' tabs

- **chat**, **wiki**, **links**: where each is kept (the nodes with role `store`);
- **files**: [files and storage](/admin/files), [backups](/admin/backups);
- **mail**: [mail administration](/admin/mail);
- **web**: [sites](/admin/web).
