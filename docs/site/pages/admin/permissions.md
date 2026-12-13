# Permissions of modules

Admin → **permissions** gives **modules** permissions over the OU tree, the same tree people's roles
follow. A module is either

- a **module instance** of node control (`module:<name>`, such as `module:mail`), or
- a **program signing in with osada** (`app:<client>`, from [sign-in for apps](/admin/sign-in-for-apps)),
  such as an HR system that makes accounts.

## By itself, and for a person

A module acts in one of two ways:

| | the module acts | it may |
|---|---|---|
| **by itself** | with a **module key** | what it is given, OU by OU, in the matrix |
| **for a person** | for someone signed in to it (with the token osada gave it for that person) | **exactly what that person may do**, on the same OUs and objects, if the module **acts for the signed-in person**; minus its cap, if it has one |

So a person who is admin of `/EMEA` gets, through a module that acts for them, admin of `/EMEA`
through the module too, and nothing anywhere else; the module needs nothing set per OU for that.

## The matrix (by itself)

Pick a module at the left. Its matrix has a row per OU and a column per permission: tick what the
module may do there by itself, then **save** the row. A permission given in an OU reaches every OU
below it, as roles do: **✓** given here, **↓** from above; hover a cell to see which OU's grant gives
it. `cluster-manage` is given at the root only.

Giving or taking a permission needs **roles-grant** in that OU and holding that permission there
yourself. Every change is in the admin log (`module_permissions_set`).

## Acting for a person

Under the matrix, **acts for the signed-in person** is one switch per module. Off (the default),
a module called with a person's token may do nothing. On, it has that person's permissions,
wherever they have them, as they change.

The **cap** is optional: the permissions ticked there the module never gets, anywhere, even when
the person has them ("the person's rights, minus …"). For example a portal that may manage people
for whoever signs in to it, but never set passwords: on, cap `password-set`.

Turning it on, changing the cap or turning it off needs **roles-grant** at the root and holding
there yourself every permission it lets the module use (all but the cap); a cap is the way to give
it with fewer. Changes are in the admin log (`module_follow_set`).

**for a person**: type a user name and **show**. A table then shows, OU by OU, what that person
has, what the module gets for them (*follows anna*, or *follows anna, minus …* where the cap takes
something away) and what the module may do there by itself.

0.3.29's delegated permissions per OU no longer count. Where one is left, its OU's row in the matrix
says so, and saving the row clears it.

## Module keys

A module acts by itself with a key: **new key** under its matrix (roles-grant at the root). The key
(`osm_…`) is shown once; osada keeps only its sha256. **remove** ends it at once. Keys are in the
admin log (`module_key_made`, `module_key_dropped`), and everything a module does is logged with the
module and how it acted (`module`, `module_mode`).

## The module API

Modules call `https://<osada>/api/module/v1/…` with `Authorization: Bearer <module key>` (own) or
`Authorization: Bearer <osada access token>` of a program's OIDC client (for the person the token is
for; the program must act for the signed-in person). JSON in and out.

| call | needs | does |
|---|---|---|
| `GET whoami` | | the module, how it acts (`mode`: `own` or `for_person`), the person, whether it acts for people (`acts_for_person`) and its `cap`, and its permissions in each OU |
| `GET users?ou=<id>` | directory-read | the users of the OU: `id`, `name`, `display`, `disabled` |
| `POST users` `{name, display, ou, password}` | directory-manage | a new account |
| `POST users/update` `{id, display?, disabled?, password?}` | directory-manage, account-lock, password-set | changes an account |
| `POST groups/member` `{group, user, member}` | directory-manage (the group's OU), directory-read (the user's) | in or out of a group |

A refusal is `403` with `{"error": "you have no … right in /…"}`; a key or token osada does not know,
`401`.

Built-in module instances do what they do inside osada (mail keeps its mailboxes, for example)
without asking the matrix; their rows are for what they do through the module API, with a key.
