# Query

Admin → **query** runs queries over every dataset of the cluster's logs (and the users table). It
needs the `auditor` or `security-admin` role, or `admin`, at the root. Readers over a smaller OU see
their OU's sign-in and admin lines.

## The language

A query is **stages joined by pipes**, as in sift:

```
dataset = http | filter status >= 400 and client insubnet "10.0.0.0/8"
  | stats count() as n, dc(path) by client | filter n > 5 | sort n desc | limit 20
```

| stage | what |
|---|---|
| `dataset = <name>` | where to start |
| `filter <expression>` | keep matching lines (also `where`) |
| `search "<text>"` | lines with the text anywhere |
| `fields a, b, c` | keep these fields |
| `alter x = <expression>` | a new field (also `eval`) |
| `stats <aggregations> by <fields>` | counts, sums, distinct counts… per group (also `comp`) |
| `timechart` | counts over time |
| `top <field>` | the most frequent values |
| `dedup <fields>` | one line per value |
| `sort <field> [asc\|desc]` | order |
| `limit <n>` | at most n |

Expressions: `=`, `!=`, `<`, `>`, `<=`, `>=`, `and`, `or`, `not`, `contains`, `startswith`,
`endswith`, `~=` (a regular expression), `in (…)`, `insubnet` / `incidr`. Aggregations such as
`count()`, `dc(field)`, `sum`, `avg`, `min`, `max`. The time range comes from the page.

A query becomes one SQLite query on a read-only connection, with limits on time and rows. A query
has at most 8000 characters, and brackets, calls, `not` and minus nest at most 256 levels deep;
long chains of `and`, `or` and `+` are fine.

## Typing it

Under the caret, the box suggests what may come next: stages after `|`, datasets after
`dataset =` (all of them when nothing is typed yet), fields after `filter`, `fields`, `by`, the
operators after a field, the values the logs hold after an operator, aggregations, `asc` and
`desc`. **Nothing is chosen until you choose**: arrow down to the first, Enter or Tab takes it, or
a click; Enter with nothing chosen is Enter. Escape hides the list, ctrl+space shows it.

## A few queries

```
dataset = auth | filter event contains "fail" | stats count() as n by user, addr | sort n desc
dataset = files | filter class in ("restricted", "confidential") | fields _time, user, op, path, client, how
dataset = http | filter status = 404 | top path
dataset = actions | filter event contains "share" | sort _time desc | limit 50
dataset = users | filter unchanged_days > 365 | fields name, ou, factors, unchanged_days
```

The fields of the main datasets (every line also has `_time` and `_node`):

| dataset | fields |
|---|---|
| `auth` | event, user, name, actor, actor_name, sid, addr, why, ended, factors |
| `admin` | event, actor, actor_name, sid, addr, target |
| `http` | front, host, site, client, method, path, query, status, bytes, ms, ua, referer, user, sid |
| `files` | op, class, user, path, to, bytes, how, client, sid, saves, secs |
| `actions` | event, app, user, sid, client, target, detail, ref, ua |
| `users` | name, display, ou, state, admin, roles, member_of, access_to, outside, mailbox, factors, password_set, password_days, totp_set, unchanged_days, last_sign_in, secrets_here, id |
| `alerts` | rule, severity, key, count, note, detail |
| `bans` | action, addr, rule, until, times, by |

Field names differ per dataset: admin → logs → **datasets** lists each one's fields, lines, oldest
and newest; a click there opens it here.

## The chain of a sign-in

A sign-in can be followed through everything it did: **chain** on a line of the results, a session
on a user's card, or `/admin/chain/<session>`. The page draws:

- the sign-in, and **every address** the session was used from (the sign-in's, others, the
  cluster's nodes, private ones). An address used after the session ended is red;
- the programs it signed in to through osada, and the addresses their tokens came from.

A click on any of them shows what it is, with its lines below by kind: requests, files, actions,
admin, sign-in, tokens. The person's other sign-ins a week before and after are listed too. An
address opens in RIPEstat (in your browser), and everything opens in query.
