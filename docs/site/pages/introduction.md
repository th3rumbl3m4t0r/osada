# Introduction

osada keeps the files, the wiki, the accounts and the conversations of a household or an
organisation on machines you run. One program does all of it: `osada`, written in Rust, with its
pages in plain JavaScript and no build step. It is free software under the GNU AGPL-3.0.

## The parts

Everything osada does is a **module**, and every module lives somewhere in a **cluster** of
**nodes**:

- the **first node** keeps the data: files, wiki, accounts, logs. It also holds the cluster's
  certificate authority. It can run anywhere: at home behind NAT, at a provider, on a laptop;
- **edges** answer the public names (https on 443, http on 80) and relay to the nodes that hold
  the data. One edge can run on the first node's own machine. Edges keep copies of osada's pages
  and, if you like, of files and public links, so the site stays quick and public links keep
  working while home is away;
- **other nodes** store files, cache, or run sites. A storage group spreads files over several
  of them as a mirror or with parity.

The nodes talk to each other over **QUIC links** secured with the cluster's own certificates. A
node that only one other node can reach (a private network, no internet) joins through that node.
Its traffic then takes routes through the other nodes.

You can start with one machine and add nodes later. Nothing has to be planned up front.

## The words this wiki uses

| word | meaning |
|---|---|
| **instance** | one osada installation, named after its first certificate's first name (`osada // <instance>` in every page's header) |
| **node** | one running `osada` with its own data folder; a machine may run two (the first node and its edge) |
| **edge** | a node with the role that answers https for the public names |
| **OU** | an organisational unit: a part of the organisation (the default ones are `users`, `web` and `services`), with its own people, rules and administrators |
| **UPN** | the name of a person across instances: `name@<UPN domain>`, by default the instance's name |
| **place** | where files are: your home, a group folder, an SFTP storage, a share |
| **metaplace** | a view over many places: pictures, search, shared with everyone |
| **classification** | a level a file or folder carries: *for internal use*, *restricted*, *confidential* |
| **federation** | instances that know each other and share files across |
| **site** | a website the cluster serves: a static folder, a container, or another server |

## What osada is not

- It is not a mail server. Mail is [Stalwart](https://stalw.art), which `osada-setup mail` installs
  and osada administers.
- It is not a sync client for whole drives. The [desktop app](/desktop/) opens files in place over
  WebDAV and locks them while a program has them open; [osada-sync](/using/sync) keeps chosen
  folders (a KeePass database, say) the same on several computers, both ways.
- osada's own policy for SELinux confinement is not packaged yet. Its services run unconfined
  (`unconfined_service_t`), which works with SELinux enforcing.

## The history in brief

osada began as a single-machine file server for one household (0.1), then became a cluster
(0.2) and gained the office, the desktop app, the calendar and federation (0.3). The
[releases](/project/releases) page lists every published version.
