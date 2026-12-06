# Sign-in for apps

osada is an **OpenID Connect provider**: other programs on the network (Grafana, Gitea,
oauth2-proxy in front of a site without a login of its own, your own apps, phone apps) can send
people to osada to sign in, and get back who they are.

Admin → **apps** (sign-in for other programs) lists the programs: kind (public with PKCE, or with a
secret), redirect URIs, who may sign in, how many are signed in, when last used. **add program**
makes one:

- **name**: the program's `client_id` (a-z 0-9 . _ -), which cannot be renamed;
- **redirect URIs**: where osada may send the browser back to, one a line, matched exactly;
- **who may sign in**: names; empty means every account;
- **public**: for apps that cannot keep a secret (on a phone, or all in the browser). They get no
  secret and must use PKCE. The others get a **client secret**, shown once; **new secret** makes
  another and the old one stops working.

Removing a program ends every token it was given. Changing a password or disabling an account ends
that person's tokens.

The issuer is the instance's public address (`OSADA_OIDC_ISSUER`); discovery is at
`https://<instance>/.well-known/openid-configuration`. The webmail's client, `maildot`, is made by
`osada-setup mail`.

Everything a program needs, with examples (oauth2-proxy in front of nginx, a program of your own):
[Sign-in with osada (OpenID Connect)](/dev/oidc).

Every sign-in of a program through osada is in the `actions` log: the sign-in with its grant, the
tokens for the code, each refresh, a reused code.
