%global debug_package %{nil}

Name:           osada-desktop
Version:        %{ver}
Release:        1%{?dist}
Summary:        osada desktop: your osada's files on this computer (GTK 4)
License:        AGPL-3.0-only
URL:            https://wiki.example.org/desktop/
Source0:        osada-desktop-%{version}.tar.gz
ExclusiveArch:  x86_64

Requires:       gtk4 >= 4.14
Requires:       glib2
Requires:       shared-mime-info
Recommends:     libsecret
Recommends:     dejavu-sans-mono-fonts
Recommends:     gvfs
Recommends:     osada-sync
Suggests:       maildot

%description
osada desktop shows your osada's places and folders. A file opens in a program of this
computer: locked in osada while it is open, each save going back up at once, a copy next to it
when someone else took it meanwhile. Office files open in osada's office in the system's default
browser, with everyone in them at once. osada in Files (a WebDAV place), synced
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
