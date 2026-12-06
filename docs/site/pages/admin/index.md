# The admin page

**admin** (in the header, for those with an administrative role) is one page with a tab for each
part of the cluster. Which tabs you see depends on your roles: an administrator of one OU sees
that OU's people and sites, an administrator of the whole cluster sees everything.

| tab | what |
|---|---|
| **nodes** | the nodes, their roles, the map, links and routes, drives, certificates ([nodes](/admin/nodes)) |
| **idp** | the OU tree, groups, roles, sign-in rules, where secrets are kept ([IdP](/admin/idp)) |
| **files** | storage, storage groups, limits, backups, the files service ([files](/admin/files), [backups](/admin/backups)) |
| **mail** | mail instances, domains, mailboxes, mail logs ([mail](/admin/mail)) |
| **web** | sites: static, containers, other servers ([web](/admin/web)) |
| **chat**, **wiki**, **links** | where each of these modules is kept |
| **dns** | the records each name needs, checked ([certificates and DNS](/admin/certificates-dns)) |
| **users** | every account: state, OU, groups, factors, storage, outside networks, sessions |
| **logs** | log settings, datasets, rules and bans ([logs](/admin/logs)) |
| **query** | queries over every log ([query](/admin/query)) |
| **modules**, **collections** | module instances and access to them; the replicated collections ([modules](/admin/modules)) |
| **proxies** | other programs behind osada's sign-in ([proxies](/admin/proxies)) |
| **apps** | sign-in for apps: OpenID Connect clients ([sign-in for apps](/admin/sign-in-for-apps)) |
| **federation** | other instances, open or closed federation ([federation](/admin/federation)) |

The top of the page says which node you are connected to (and which answers, when an edge
relays), which node holds the cluster log, and the cluster log's position.

## Tables

Every table is the same **grid**:

- ▶ **run** and **filter** at the left of its toolbar, the count, extras and ⚙ (columns, page size)
  at the right;
- **filter** folds out a builder of OR-groups of AND-conditions (contains, begins with, ends with,
  regular expressions, in a subnet and more);
- a quick-filter row under the column names goes into the builder on Enter;
- headers sort.

Tables are made for a million rows: the node filters, sorts and pages, and the page shows one page
and the count. Anything picked from what people make (users, groups, OUs, nodes) is a **picker**:
type for matches, or 🔍 for all of them in such a grid.

## Roles

Administrative rights are **roles**, granted to an account or a group over an **OU and everything
below it**:

| role | may |
|---|---|
| `admin` | everything, over its OUs |
| `infrastructure-admin` | node control, handovers, log settings (granted at the root) |
| `security-admin` | OU security (tier 0, second factor, secrets), locking accounts, the logs |
| `user-admin` | users and groups, their passwords |
| `ou-admin` | the OU tree below, and where its domains go |
| `auditor` | read the directory and the logs |
| `reader` | read the directory and the OU settings |
| `ediscovery-reader` | read the accounts' data: files, mail and so on |

Every change made on this page is written to the **admin log**, with who made it, the session and
the address.
