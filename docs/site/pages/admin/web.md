# Sites

Admin → **web** lists the **sites** the cluster serves: their names, kind, the edges they are
exposed on, the node they run on, their state and certificate. Every administrator sees the sites of
the OUs they manage; new sites go to the OU `web` by default.

## What a site is

- **names**: the host names it answers (`www.example.org`), or none;
- **exposed on**: the edges that answer those names;
- **runs on**: the node with its folder or container. An edge passes requests for a site that runs
  elsewhere over the node link;
- **content**:
  - **static**: a folder, `<data>/web/<site>/` on the node it runs on. The folder may be a link to a
    folder in osada's files (a person's, set by them), served from home over the link and kept on the
    edge. Next to a file, a compressed copy (`x.br`, `x.gz`) goes to browsers that take it;
  - **container**: podman on the node that runs it (an image, a port, named
    volumes or a folder of osada's files, the environment), restarted always. The page pulls and
    upgrades it (pull, recreate with the same settings, remove the old image), restarts and stops it,
    and shows its state and the tail of its log;
  - **upstream**: another web server, proxied;
- **routes** by path prefix to other content;
- **front**: `tls` (a certificate, see [certificates](/admin/certificates-dns)) or `cloudflare`
  (plain http from Cloudflare's addresses only, the visitor from `CF-Connecting-IP`);
- **headers** of its own (transfer headers and `Set-Cookie` refused);
- **signed in only**: osada checks that the visitor is signed in before the site sees the request.

## Sites at /web/<site>/

A site may also, or only, be at `/web/<name>/` on osada's own names (*under web*). Its pages then
share osada's origin, so only administrators with infrastructure rights make them; osada's cookies
and `Authorization` are not passed to it, its `Set-Cookie` is dropped, and its redirects stay under
`/web/<name>/`.

::: warning A site at /web/ can act as its visitors
osada keeps its cookies from the site, but the site's own scripts still run in osada's origin and
can call osada's API as whoever opens them. A flaw in the site (an XSS in Media, in the office
suite, in any app) then becomes a takeover of that person's osada account, an administrator's too.
Give a site a **host name of its own** where you can, and use `/web/` only for sites you trust and
keep up to date. The site dialog says so when *under web* is turned on.
:::

## The office site

The office is a site of this kind, marked **office** (one at most). Its folder holds LibreOffice
compiled to WebAssembly and osada's page around it. From osada's sources:

```
deploy/zetaoffice-site.sh /var/lib/osada/node/web/zetaoffice osada
```

then the site, in admin → web → add a site, or with `osada web import` (see
[the command line](/admin/command-line#osada-web-import)):

```
{"zetaoffice": {"title": "office (LibreOffice in the browser)", "node": "<the node>",
 "site": {"names": [], "under_web": true, "office": true, "content": {"kind": "static"},
          "headers": {"Cross-Origin-Opener-Policy": "same-origin",
                      "Cross-Origin-Embedder-Policy": "require-corp"}}}}
```

`ZETA_DIR=<folder>` takes osada's own build of the engine (with Basic and VBA, built from
`deploy/office-engine/`) instead of ZetaOffice's public one.

## The logs of sites

Every request a node answers is a line in the `http` log: node, front, host, site, client, method,
path, status, bytes, time, browser. See [logs](/admin/logs).
