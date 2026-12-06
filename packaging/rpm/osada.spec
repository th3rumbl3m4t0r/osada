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

%files mail
%doc %{_docdir}/osada-mail/README
%dir %{_datadir}/osada
%{_datadir}/osada/maildot-webmail-*.zip

%changelog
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
