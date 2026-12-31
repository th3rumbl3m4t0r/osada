# osada's RPM (EL9, EL10, Fedora). The binary is built beforehand (packaging/build-repo.sh, on EL9:
# glibc 2.34, so the same one runs everywhere); Source0 has it with osada-setup and the docs.
%global debug_package %{nil}
%global __strip /bin/true

Name:           osada
Version:        %{ver}
Release:        %{rel}%{?dist}
Summary:        Self-hosted files, wiki, sign-in and groupware for a household or an organisation
License:        AGPL-3.0-only
URL:            https://repo.th3rumbl3.com/
Source0:        osada-%{version}.tar.gz
ExclusiveArch:  x86_64

BuildRequires:  systemd-rpm-macros
Requires:       systemd
Requires:       shadow-utils
Requires:       util-linux
Requires:       iproute
Requires:       hostname
Requires:       curl
# not Recommends: a firewalld pulled in is enabled by the preset and would start, closed, at
# the next boot on a VM that had none
Suggests:       firewalld
# the search reads PDFs' text itself (pdf-extract, Round 49); pdftotext, when it is there, for
# the PDFs it cannot read
Suggests:       poppler-utils
Suggests:       podman
# the office's editors for .docx, .xlsx and .pptx, in the version this osada goes with
# (deploy/craft/craft.lock; the node that has the files serves them, an edge does without)
Recommends:     osada-office >= %{?craft_pin}%{!?craft_pin:1}

%description
osada: files (with versions, sharing, public links, sync for the apps), a wiki, sign-in for
other programs (OpenID Connect), chat, and mail through Stalwart, on one machine or spread over
several (a first node that keeps the data, edges that answer https and relay to it). osada-setup
makes a node: the first one of a new cluster, an edge, another node, certificates, mail.

%package mail
Summary:        osada's mail: Stalwart, the mail server, for osada-setup mail
Requires:       osada = %{version}-%{release}
Requires:       stalwart >= 0.16
Requires:       python3

%description mail
Pulls in Stalwart (the mail and groupware server), the webmail (maildot) and what osada-setup
mail needs to set it all up behind an osada node: Stalwart's name, domain, Let's Encrypt, DKIM,
the webmail signing in with osada, and the mail instance in the cluster; osada then keeps the
mailboxes (admin -> mail).

%prep
%setup -q

%install
install -Dm755 osada %{buildroot}%{_bindir}/osada
install -Dm755 osada-setup %{buildroot}%{_sbindir}/osada-setup
install -Dm644 INSTALL.md %{buildroot}%{_docdir}/osada/INSTALL.md
install -Dm644 README.md %{buildroot}%{_docdir}/osada/README.md
install -Dm644 LICENSE %{buildroot}%{_licensedir}/osada/LICENSE
install -Dm644 mail.txt %{buildroot}%{_docdir}/osada-mail/README
install -Dm644 -t %{buildroot}%{_datadir}/osada maildot-webmail-*.zip

%preun
%systemd_preun osada.service osada-web-agent.service osada-node.service osada-node-web-agent.service

%postun
# an upgrade: the services that run restart on the new program
%systemd_postun_with_restart osada.service osada-web-agent.service osada-node.service osada-node-web-agent.service

%files
%license %{_licensedir}/osada/LICENSE
%doc %{_docdir}/osada/INSTALL.md
%doc %{_docdir}/osada/README.md
%{_bindir}/osada
%{_sbindir}/osada-setup
# the webmail: osada serves it at /mail (Round 51); osada-setup mail also gives it to Stalwart
%dir %{_datadir}/osada
%{_datadir}/osada/maildot-webmail-*.zip

%files mail
%doc %{_docdir}/osada-mail/README

%changelog
* Thu Dec 31 2026 osada <packages@repo.th3rumbl3.com> - 0.3.44-1
- security review of every call, link and file path; please upgrade edges and nodes too
- a sign-in, a session or a sign-in half done ends when the password changes; adding a key, a second
  factor or an app password asks for the password again; on https the session's cookie belongs to
  the host alone (__Host-)
- roles: what no right names is refused; nobody hands out, or changes the holder of, rights beyond
  their own
- files: nothing leads out of a folder over links on the disk. A link in a home to a place outside of
  it is followed only when OSADA_LINKS_TO (folders, separated by :) names that place
- group storages: moving or deleting "Docs" no longer takes "docs" with it
- log queries, table filters and rules have bounds: none can take a node's memory
- limits for locks, chat, shares, uploads, federation and connections; an SFTP server that answers with
  nonsense or without end is let go
- changing the server of a mount, a storage or the log shipping asks for its password again: a kept
  secret does not go to another server
- the root agent writes its files as the node's own user, so links planted there lead nowhere
- osada-setup puts the services of a new node into a tighter sandbox and lets them take 80 %% of the
  memory; a node that is there already keeps its units (the wiki, upgrading, has the same for them)

* Sat Dec 26 2026 osada <packages@repo.th3rumbl3.com> - 0.3.43-1
- chat on a phone: the page is as wide as the screen (a room's last message in the list made it as
  wide as that message), and the rooms and the open room take turns, with a way back

* Sat Dec 26 2026 osada <packages@repo.th3rumbl3.com> - 0.3.42-1
- admin, dns: TLSA records are looked up (each was shown as an error), and two DMARC or two SPF
  policies at one name are shown as wrong: receivers then use neither, even when one of them is the
  wanted one
- osada-office is also a .deb, for Debian and Ubuntu

* Thu Dec 24 2026 osada <packages@repo.th3rumbl3.com> - 0.3.41-1
- a mailbox that is a domain's catch-all (*@domain) can also send as any address of the domain nobody
  else has, from the webmail and from mail programs, signed (DKIM) for that domain, so DMARC passes.
  Until now such mail went out through the mailbox's main address, and receivers refused it where the
  domain's DMARC policy says reject. osada sets a sub-addressing rule on the domain in Stalwart
  (1.2.3 or later) and gives the mailbox an address of its own there when it has none; a rule
  somebody set themselves is left alone

* Wed Dec 23 2026 osada <packages@repo.th3rumbl3.com> - 0.3.40-1
- the office for .docx, .xlsx and .pptx is WordCraft, GridCraft and DeckCraft (ArtCraft's, with
  osada's part built in; the package osada-office): several people in one document at the same time,
  every change at once with everyone, one's own undo, saved into the file by itself. LibreOffice
  stays for all the other formats, and for these too where somebody wants it (the editor's menu, or
  settings → editing documents)
- the same documents in windows of their own: osada desktop 0.4 with the package osada-craft; no web
  engine and no WebAssembly there
- without a connection: a file nobody else has goes on being edited and opens again; a shared one is
  read only until there is one, or it can be checked out for some days (only that person writes it;
  the others see who has it and until when)
- what another program writes to a file while people have it open is taken into the document
- a stream of live events over a connection that is gone is noticed within a minute
- the log no longer has "Query returned no rows" for people without a chosen skin

* Sun Dec 20 2026 osada <packages@repo.th3rumbl3.com> - 0.3.39-1
- new installations get Stalwart 1.3.1 (the `stalwart` package and `osada-setup mail`): the
  submission listener on 587 (STARTTLS), the webmail with the manifest 1.x asks for
  (stalwart-app.json, also added to the packaged maildot), sign-in through osada with 1.x's
  OIDC fields, and people of the server finding each other for calendar sharing
  (x:Sharing allowDirectoryQueries)
- the `stalwart` package does not replace a 0.16 that still has its 0.16 store (1.x cannot read
  it): the upgrade stops with a message; INSTALL.md and the wiki say how to move it with
  stalwart-migrate ("Stalwart 0.16 to 1.x"). It now needs ca-certificates
- Stalwart's logs in osada (admin → logs) with Stalwart 1.x: its webhook at level trace (1.x
  left failed sign-ins and administration out at its default level), administration read from
  1.x's command, and times from createdAt; the mail nodes set the webhook again
- a node shows the Stalwart that runs (its program and store, also when a 1.x runs beside a
  kept 0.16), and the nightly mail snapshot (deploy/production/stalwart-snapshot.sh) copies
  that store and program
* Sat Dec 19 2026 osada <packages@repo.th3rumbl3.com> - 0.3.38-1
- post-quantum key exchange: osada's TLS runs on aws-lc-rs and offers X25519MLKEM768 first
  (HTTPS, the edge, ACME, outgoing requests, node links)
- the cluster's own certificates can move to post-quantum ones: a CA on SLH-DSA-SHA2-256s, node
  certificates on ML-DSA-87, each node's Classic McEliece key named in its certificate; node links
  then agree on X25519 + ML-KEM-1024 + Classic McEliece. osada pki status, pq-init, pq-request,
  pq-sign, pq-install, pq-trust; OSADA_PKI=pq-only, OSADA_LINK_PQ=require
- once every node has moved, the old P-256 CA key can go: the node with the post-quantum CA's key
  still makes join tokens, and a node that joins gets its post-quantum certificate at the join
- links through other nodes take the post-quantum certificates (a larger handshake buffer)
- mail: works with Stalwart 1.x as well as 0.16 (a domain's on/off)
- web sites: a site's container from before the rename (shelf-web-<name>) starts again after a
  reboot
- advisories: serde_json 1.0.157, url 2.5.9, curve25519-dalek 5.1.0, p521 0.14.1

* Sun Dec 13 2026 osada <packages@repo.th3rumbl3.com> - 0.3.34-1
- the office in a file's page (LibreOffice behind the page, kept for the folder's views and the
  next file) no longer shows up at the bottom of the folder's page a while after leaving a file,
  as a frame whose buttons did nothing: its look is in osada's main style sheet now, not in the
  file page's, which goes 15 s after the page
- osada desktop (0.3.1 and later) paints itself in the look the account chose in osada (x11 or
  modern, night, day or as the device): /api/desktop/me says it

* Wed Dec 09 2026 osada <packages@repo.th3rumbl3.com> - 0.3.33-1
- admin → web, a site's card: turning on "also at /web/<name>/" now shows a warning: such a site
  shares osada's origin, so a flaw in it (an XSS in Media, the office suite, any app) becomes a
  takeover of its visitors' osada accounts; better a host name of its own, /web/ only for sites
  you trust and keep up to date

* Wed Dec 09 2026 osada <packages@repo.th3rumbl3.com> - 0.3.32-1
- security (a review against the first-year advisories of Nextcloud, ownCloud and OpenCloud):
  - what is shared with you or with everyone ends with you: it can no longer be shared on, linked
    publicly or given an API key (before, a read-only everyone-share could be shared on with
    write); a group folder's members still share from it, also outside; API keys are for your home
    and your SFTP storage
  - an authenticator code: at most three wrong codes per 30-second step, across sign-ins; then
    osada waits for the next code
  - log queries and rules: brackets and calls nest at most 256 levels (a deeper query ended the
    node); queries stay up to 8000 characters
  - signing in with ?next= leads only to this site (a tab or line break in it could lead away)
  - a file opened from a federated instance has this instance's type and sandbox, never the
    other's
  - group folders have a storage limit: their OU's, counted over the folder
  - the webmail's proxy keeps encoded dots as names and sandboxes what it passes on
- a favicon (/favicon.ico, /favicon.svg)

* Mon Dec 07 2026 osada <packages@repo.th3rumbl3.com> - 0.3.31-1
- a file only looked at follows its changes: every 5 seconds (while the tab is in view) osada asks
  whether it changed, and shows the new version where you were in it (text, Markdown, pictures,
  PDF, tables and the other views; not videos and music while they play, and not the office's
  view, which follows its edits itself)
- files on a phone: the places fold to one line over the list, the toolbar is one line (upload,
  new, filter), and what can be done with a file comes in a bar under the list once a row is
  tapped, only what can be done; on touch screens wide enough for the time column the size is the
  last column, at the right edge
- the webmail's keys page: "from a file…" is a button now, and a wrong passphrase turns the field
  red and says "wrong passphrase: the key is still locked" (maildot itself said nothing)

* Mon Dec 07 2026 osada <packages@repo.th3rumbl3.com> - 0.3.30-1
- admin → permissions: a module acts for a person with one switch, "acts for the signed-in
  person": it then has exactly that person's permissions, on the same OUs, nothing set per OU;
  an optional cap takes permissions away everywhere ("the person's rights, minus …"). "for a
  person" shows OU by OU what the person has and what the module gets. 0.3.29's delegated
  permissions per OU no longer count (the matrix shows any left; saving the row clears them)
- the module API: whoami says mode own or for_person, acts_for_person and the cap
- the webmail follows your look: in the modern look (or a theme over it) maildot has osada's
  colours, font, soft corners and cards, night or day as osada, and changes with it at once

* Mon Dec 07 2026 osada <packages@repo.th3rumbl3.com> - 0.3.29-1
- admin → permissions: modules (module instances, and programs signing in with osada) get
  permissions over the OU tree, a matrix per module: own (the module by itself, with a module
  key) or delegated (for a person signed in to it, never more than that person may do); grants
  reach the OUs below and each can be followed to where it comes from; "for a person" shows what
  the module may do for someone
- the module API (/api/module/v1/): whoami, users of an OU, new accounts, changes to accounts,
  group membership, each only where the module may

* Sun Dec 06 2026 osada <packages@repo.th3rumbl3.com> - 0.3.28-1
- the webmail is inside osada: mail opens maildot on osada's own page (at /mail), signed in
  with your osada account, and maildot reaches the mail server through osada, so the browser never
  goes to the mail server's own name; "open in a new tab" shows it alone
- the packages: the webmail's files are in the osada package (they were in osada-mail)

* Sun Dec 06 2026 osada <packages@repo.th3rumbl3.com> - 0.3.27-1
- admin → mail → mail server: the mail server's own settings, those every mail server has:
  the spam filter on or off and its scores, trusted senders, greylisting, the SPF, DKIM, DMARC and
  ARC checks of incoming mail, the largest message and number of recipients, when the trash is
  emptied, IMAP's plain-text sign-in; and the addresses Stalwart blocks, to unblock or block by hand.
  A setting written in Stalwart by hand is shown as custom and left alone

* Sun Dec 06 2026 osada <packages@repo.th3rumbl3.com> - 0.3.26-1
- every page uses the whole width of the window, in both looks (settings, shared, links, the
  wiki, the start page, admin); the log query's results too, with a sideways scrollbar above
  them as well as under them, both bigger
- the modern look no longer flickers between pages: the menu keeps its place and icons while a
  page loads, admin's tabs no longer open again, pages no longer fade in
- pages no longer stop answering after many moves between the start page, chat and the files:
  chat's long poll went through the offline cache and held a connection after its page had gone

* Sun Dec 06 2026 osada <packages@repo.th3rumbl3.com> - 0.3.25-1
- looks: x11 (as before, the default) or modern, a menu at the left with an icon for everything,
  narrowed to its icons by the arrow at its top, admin's tabs under admin, night / day / as the
  device, soft corners and motion; chosen in settings → look and kept with the account
- themes: anyone can write a style sheet of their own over x11 or modern (settings → look → new
  theme, shown on the page while written) and share it with everyone on the instance
- the search reads PDFs' text itself (no poppler-utils needed); every file is read again once

* Sun Dec 06 2026 osada <packages@repo.th3rumbl3.com> - 0.3.24-1
- the search: the words found are marked in the accent's tint with full-strength bold text
  (the yellow made them hard to read, at night above all)

* Sun Dec 06 2026 osada <packages@repo.th3rumbl3.com> - 0.3.23-1
- classification of files and folders: for internal use (no public links), restricted (named
  people only, here or on other instances), confidential (named people of this instance only); a
  folder's applies to what is in it; checked when a share or link is made and on every use
- shared with everyone: a file or folder for every account of the instance (read or change)
- the search: every file a person may open, by name, by words in it (office files' text read
  out: Word, Excel with or without macros, PowerPoint, OpenDocument, RTF, PDF with poppler-utils,
  plain text) or by a regular expression
- the files log has a class column; every open of a restricted or confidential file is logged
  whatever the files log's level (log settings)

* Sun Dec 06 2026 osada <packages@repo.th3rumbl3.com> - 0.3.22-1
- the files list in osada desktop (0.2.4): a right click is its menu, with every way to open the
  file on this computer (osada's office or page, each program for its type, as the system does,
  open with…) and the list's own (open, edit, download, rename, move, share, versions, delete;
  on the empty part: new …); the "on this computer" buttons are gone (their choices are in it)

* Sun Dec 06 2026 osada <packages@repo.th3rumbl3.com> - 0.3.21-1
- the calendar: a calendar shared with you can be shown in a window of its own beside yours (as
  in maildot), from its settings (…) next to it, with a colour of your own; these choices and the
  hidden ones follow you to every browser; a long calendar name no longer covers its … button;
  an occurrence of a repeating event says how the series repeats

* Sun Dec 06 2026 osada <packages@repo.th3rumbl3.com> - 0.3.20-1
- the calendar: month, week, day and agenda; calendars made, coloured, shown or hidden, shared,
  and those shared with you beside yours; events with repeats (one skipped or changed, or the
  series), a reminder, where, notes, private, and how the time shows: busy, tentative, free or
  not available; people of every part of the organisation (any mail server) or outside included,
  their answers, answering invitations; everyone's availability when planning, and the next time
  all are free
- status: available, busy, away, not available or automatic (working hours and the calendar),
  with a note and an end; working hours per weekday in a time zone; everyone's status on the page

* Sun Dec 06 2026 osada <packages@repo.th3rumbl3.com> - 0.3.19-1
- in osada desktop, opening a file (a click on it) is reading: osada's office read only (with its
  edit switch) or a read-only copy in the program set for it; edit is for changing it

* Sun Dec 06 2026 osada <packages@repo.th3rumbl3.com> - 0.3.18-1
- in osada desktop a click on a file opens it as the app's settings say: an office file in osada's
  office in a window of its own (the whole screen, LibreOffice from the app), else in the chosen
  program or as the system does; the files list stays; osada's file pages hold no LibreOffice in a
  frame there (it was a small, cut-off office, also after closing a file)

* Sat Dec 05 2026 osada <packages@repo.th3rumbl3.com> - 0.3.17-1
- WebDAV at /dav/ (classes 1 and 2, with locks) for GNOME Files, LibreOffice and other WebDAV
  clients: the home, groups, mounts and what is shared with you; signed in with a desktop / WebDAV
  password made in the settings (never the osada password), each removable on its own
- a file open in a program (osada desktop 0.2.0, a WebDAV client's lock) is locked: osada's pages
  say who has it open and where, and do not change it meanwhile; no lock is given while someone
  edits the file in osada's office
- osada desktop 0.2.0's questions (/api/desktop/); osada's office takes LibreOffice's files from
  osada desktop when it has them (no download)

* Sat Dec 05 2026 osada <packages@repo.th3rumbl3.com> - 0.3.16-1
- no addresses of the instance it was made on: the guide in the wiki takes this instance's
  (OSADA_PUBLIC_URL; at home OSADA_HOME_URL, else the sign-in issuer or the bound address on a home
  network; the Android app's download OSADA_APK_URL), else says to ask the admin; the admin pages'
  examples are example addresses; no menu of another host's apps
- the webmail is maildot-webmail 0.4.1 (mail rules as cards) without any instance's addresses;
  osada-setup mail makes this instance's copy, signing in at its osada
- the README in the package is the user-facing one

* Sat Dec 05 2026 osada <packages@repo.th3rumbl3.com> - 0.3.15-1
- Stalwart's own logs, optional (admin → mail → mail logs): basic (sign-ins, failed ones, bans,
  changes in Stalwart's administration), mail (every message's way from its session through the
  queue to the mailbox, joined by the session), trace (which mailboxes and messages each session
  reads, flags, moves or deletes); with the other logs (datasets mail_auth, mail_msg, mail_access),
  kept for the days set; Stalwart posts them signed to the mail node, never passwords or mail

* Tue Dec 01 2026 osada <packages@repo.th3rumbl3.com> - 0.3.14-1
- the office: a file's page is the office on a computer; osada draws the file at once as
  LibreOffice will (spreadsheets as Calc's grid, texts as Writer's pages, presentations and
  drawings as Impress and Draw show them), LibreOffice opens under it and takes its place; edit is
  at once (no reopening); LibreOffice waits behind osada's pages (one a tab) where the browser
  isolates a frame, views made for files nobody opened yet
- the office: live cells between those who have a spreadsheet open, clashes red in the status bar;
  osada's own toolbar and side panel around LibreOffice; the share button again
- osada's own editors (rich text, csv, text, Markdown) in the office's frame and toolbar; the
  default width of csv columns in the settings

* Sun Nov 29 2026 osada <packages@repo.th3rumbl3.com> - 0.3.3-1
- the common setup (data on nodes without public addresses, a mirror, cache-only edges): sign-in
  and the admin pages through a files leader that keeps no secrets; node control saved through any
  node; every node with IdP keeps the passwords; the links' UDP buffers (osada-setup raises the
  limits); storage groups write several stripes at once and read ahead; a files leader cut off but
  for one node no longer leaves the service without one; an only link turned off stays the last resort
- admin: one box a machine on the map, laid out without crossing lines, a map per module; placement
  problems in words; what a node keeps asked for when its storage goes; why a node does not answer
- the office: saving no longer reads the whole document (the editor stood still), waits for a pause;
  who has the file open (a number, the list on hover); osada's look

* Sun Nov 29 2026 osada <packages@repo.th3rumbl3.com> - 0.3.1-1
- a machine that reaches only one node of the cluster (a private network) joins through it: that
  node passes the join on to the first node; INSTALL.md: such machines, routes through nodes

* Sun Nov 29 2026 osada <packages@repo.th3rumbl3.com> - 0.3.0-2
- the program 0.3.0 itself: 0.3.0-1 had 0.2.0-4's by mistake (its build had failed unseen)

* Sun Nov 29 2026 osada <packages@repo.th3rumbl3.com> - 0.3.0-1
- the office (LibreOffice in the browser, with Basic and VBA) as the editor for documents,
  spreadsheets, presentations and drawings: it saves by itself and takes in what others save;
  osada-desktop for EL9 and EL10

* Tue Nov 24 2026 osada <packages@repo.th3rumbl3.com> - 0.2.0-3
- osada-setup mail sets up mail whole (webmail included); nodes anywhere, named anything; the
  header reads osada // <instance>; open federation; default OUs

* Tue Nov 24 2026 osada <packages@repo.th3rumbl3.com> - 0.2.0-2
- Fedora; osada-setup --firewall also with ufw; firewalld only suggested

* Tue Nov 24 2026 osada <packages@repo.th3rumbl3.com> - 0.2.0-1
- the first packages: osada (the program and osada-setup) and osada-mail (Stalwart)
