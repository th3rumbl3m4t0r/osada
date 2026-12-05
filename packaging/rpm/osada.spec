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
