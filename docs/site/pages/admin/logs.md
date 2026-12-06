# Logs

Every node writes log lines and sends them, in batches over its link, to the **logs authority** (by
default the node that keeps sign-in and the directory). The authority keeps the cluster's copy
(`<data>/logs/logs.db`), runs the queries and the rules. Nothing is lost while it is away: the
nodes keep their lines until they are sent.

Admin → **logs** has **go to query** at the top, then the log settings, the datasets, the rules
and the bans. Queries run on the [query](/admin/query) page.

## The datasets

| dataset | what |
|---|---|
| `auth` | sign-ins, failed ones, second factors, sessions, tokens |
| `admin` | every administrative change: who, the session, the address, the call and what was sent (secrets left out) |
| `http` | every request a node answers: node, front (tls, cloudflare, plain, passthrough), host, site, client, method, path, status, bytes, time, browser, referer, session |
| `files` | files: opens and closes of editors, changes, and at the detailed level reads too; who, the path, bytes, how (web, WebDAV, public link, SFTP storage), the session and address, and the file's **class** |
| `actions` | everything else people do: chat, shares and links made and removed, sign-ins of other programs through osada, mail osada sent for someone, calendar and contacts read (detailed), API keys, devices, app passwords, storage, restores, wiki changes |
| `alerts` | what the rules fired |
| `bans` | the addresses banned and unbanned |
| `mail_auth`, `mail_msg`, `mail_access` | Stalwart's own logs, if turned on ([mail](/admin/mail#mail-logs)) |

The users table can be queried as well.

Every line carries the **session** it came from and the **address**. A session's id is derived from
its cookie, so every node that sees a request (an edge relaying, the node answering) writes the same
id, and a cookie used after its session ended, or from elsewhere, is found under it.

## Log settings

Per log, how much is kept and for how long:

- **auth** and **admin** have floors: they cannot be turned off;
- **http**: on, kept 30 days by default;
- **files and actions**: off, **standard** (changes: uploads, saves, moves, deletions, shares;
  an editor's opening and closing as one line each, with its saves counted), or **detailed**,
  "log every user action": what is opened and read too;
- **restricted and confidential files**: *log every open of a restricted file* and *log every open
  of a confidential file*, both on by default. Every open of such a file is then logged **whatever
  the files log's level**, even when the instance logs only basic events.

The **class** column of the files log says which level the file had when it was reached (`internal`,
`restricted`, `confidential`, or empty). With the address and the session it shows **where
classified files were opened from**:

```
dataset = files | filter class = "confidential" | stats count() by user, client
```

## Rules

A **rule** is a query that runs by itself on the logs authority:

- **event**: fires for each new matching line;
- **aggregate**: fires for each result row over the last *window*, every *every*;
- **key** makes two firings one alert, **suppress** holds repeats; a **severity**; enabled or not;
- **test** shows what a run would do;
- the action: none, or **ban** (the field with the address; the ban's time, growing for an address
  banned before, up to a maximum).

A firing is a row in `alerts`. Rules are made and changed by security administrators over the root.

## Bans

The cluster's ban list is enforced by **every node that answers the internet**: refused when the
connection comes, or, behind Cloudflare, at the request by `CF-Connecting-IP`. Two rules come with
osada:

| rule | fires | ban |
|---|---|---|
| `osada-login` | 5 failed sign-ins from one address in 10 minutes | 1 hour, growing to 7 days |
| `osada-scan` | one request for a scanner's path | 1 day, growing to 30 days |

Never banned: the nodes' own addresses, private ranges, Cloudflare's addresses, and the addresses in
the settings' list. **bans** lists them, with **unban**.
