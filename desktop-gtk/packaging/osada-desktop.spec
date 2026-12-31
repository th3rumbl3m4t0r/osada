%global debug_package %{nil}

Name:           osada-desktop
Version:        %{ver}
Release:        1%{?dist}
Summary:        osada desktop: your osada's files on this computer (GTK 4)
License:        AGPL-3.0-only
URL:            https://wiki.th3rumbl3.com/desktop/
Source0:        osada-desktop-%{version}.tar.gz
ExclusiveArch:  x86_64

Requires:       gtk4 >= 4.14
Requires:       glib2
Requires:       shared-mime-info
Recommends:     libsecret
Recommends:     dejavu-sans-mono-fonts
Recommends:     gvfs
Recommends:     osada-sync
# osada's office in windows of its own: WordCraft, GridCraft, DeckCraft
Recommends:     osada-craft
Suggests:       maildot

%description
osada desktop shows your osada's places and folders. A file opens in a program of this
computer: locked in osada while it is open, each save going back up at once, a copy next to it
when someone else took it meanwhile. Word, Excel and PowerPoint files open in osada's office
in windows of its own (osada-craft), live with everyone in them; the other office files in it in the
system's default browser. osada in Files (a WebDAV place), synced
folders through osada-sync; mail and calendar are maildot's. No web engine of its own.

%prep
%setup -q

%install
install -Dm755 osada-desktop %{buildroot}%{_bindir}/osada-desktop
install -Dm644 io.github.th3rumbl3m4t0r.osada.desktop %{buildroot}%{_datadir}/applications/io.github.th3rumbl3m4t0r.osada.desktop
install -Dm644 io.github.th3rumbl3m4t0r.osada.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/io.github.th3rumbl3m4t0r.osada.svg
install -Dm644 io.github.th3rumbl3m4t0r.osada.metainfo.xml %{buildroot}%{_metainfodir}/io.github.th3rumbl3m4t0r.osada.metainfo.xml

%files
%license LICENSE
%{_bindir}/osada-desktop
%{_datadir}/applications/io.github.th3rumbl3m4t0r.osada.desktop
%{_datadir}/icons/hicolor/scalable/apps/io.github.th3rumbl3m4t0r.osada.svg
%{_metainfodir}/io.github.th3rumbl3m4t0r.osada.metainfo.xml

%changelog
* Wed Dec 23 2026 th3rumbl3m4t0r <rumbling@example.org> - 0.4.0-1
- osada's office in windows of its own: with osada-craft installed (and osada 0.3.40), .docx, .xlsx
  and .pptx open in WordCraft, GridCraft and DeckCraft, live with everyone who has them open, in a
  browser or in a window like it; saved by itself, no copy to send back, no lock
- without a connection one's own files go on in them; what osada does not have yet is kept here,
  shown in the open files, and goes up when the file is opened with a connection
- a file's menu: osada's office in the browser, check out or in (only you write it for some days)
- a file that is itself what is shared with you shows in its place and opens

* Sun Dec 13 2026 th3rumbl3m4t0r <rumbling@example.org> - 0.3.1-1
- osada's looks: x11 (a bar at the top, monospace, sharp) or modern (a menu at the left with
  osada's icons, soft), night or day, the accent; as the account has them in osada, or set here
- the right button's menu drawn as GTK's own menu (the file's choices; the folder's on no row)
- osada's office in the system's default browser (or one named in the settings); Firefox is no
  longer a recommended package

* Sun Dec 13 2026 th3rumbl3m4t0r <rumbling@example.org> - 0.3.0-1
- a GTK 4 app in Rust in place of the Electron one: no web engine of its own, no Electron
- the files window: osada's places and folders, open, read only, download, upload (drop files
  in), new folder, rename, delete, in the browser
- files open in this computer's programs as before: locked in osada, each save up at once, a
  copy next to it when someone else took it, "done" for programs that cannot be watched
- office files open in osada's office in Firefox (or Chromium), with everyone in them at once
- settings: signing in (a WebDAV password of this computer's own), the browser, how files
  open, osada in Files, the session's start, synced folders (osada-sync), maildot
- 0.2's settings carry over; sign in again (its password was sealed by Electron)
- EL 10 and Fedora 44 (EL 9 keeps 0.2.5)
