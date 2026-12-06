# osada desktop (Round 28): osada in a window of its own, and its office (LibreOffice in
# WebAssembly, with Basic and VBA) for files on this computer. Electron, with the office page and
# LibreOffice's files inside. Made by desktop/build.sh from a folder it put together (_osada_dir).
%global debug_package %{nil}
%global __strip /bin/true
# Electron's own libraries stay its own: nothing of the system is provided by them
%global __provides_exclude_from ^/opt/osada-desktop/.*$
%global __requires_exclude ^lib(ffmpeg|EGL|GLESv2|vk_swiftshader|vulkan)\\.so.*$

Name:           osada-desktop
Version:        %{_osada_version}
Release:        1%{?dist}
Summary:        osada on the desktop: its files in osada's office or your programs, locked while open
License:        AGPL-3.0-only AND MPL-2.0 AND MIT AND BSD-3-Clause
URL:            https://repo.th3rumbl3.com/
ExclusiveArch:  x86_64
Requires:       gtk3 nss alsa-lib mesa-libgbm libxkbcommon at-spi2-atk cups-libs libdrm libXcomposite libXdamage libXrandr xdg-utils glib2 shared-mime-info
Recommends:     gvfs
AutoReqProv:    no

%description
osada's desktop app: your osada (files, chat, the admin pages) in a window of its own, signed in
once. Its files open on this computer the way you choose, per file type and per file: in osada
(osada's office, LibreOffice with Basic and VBA, everyone in the file at once, its files kept on
this computer instead of loaded over the network), in a program you pick, or as the system does.
A file open in a program is locked on osada while it is open there, and each save goes up at
once; someone else having it, you open it read only or a copy of it. osada in GNOME Files over
WebDAV. Files on this computer open in the same office (osada-desktop FILE).

%install
mkdir -p %{buildroot}/opt/osada-desktop %{buildroot}%{_bindir} %{buildroot}%{_datadir}/applications %{buildroot}%{_datadir}/icons/hicolor/scalable/apps
cp -a %{_osada_dir}/. %{buildroot}/opt/osada-desktop/
cat > %{buildroot}%{_bindir}/osada-desktop <<'SH'
#!/bin/sh
exec /opt/osada-desktop/osada-desktop "$@"
SH
chmod 755 %{buildroot}%{_bindir}/osada-desktop
install -m 644 %{_osada_dir}/resources/app/ui/osada.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/osada.svg
cat > %{buildroot}%{_datadir}/applications/osada-desktop.desktop <<'D'
[Desktop Entry]
Type=Application
Name=osada
Comment=your osada: files, office, chat
Exec=osada-desktop %U
Icon=osada
Terminal=false
Categories=Network;Office;FileTransfer;
StartupWMClass=osada-desktop
D
cat > %{buildroot}%{_datadir}/applications/osada-office.desktop <<'D'
[Desktop Entry]
Type=Application
Name=osada office
Comment=documents, spreadsheets and presentations (LibreOffice in osada, with macros)
Exec=osada-desktop --office %F
Icon=osada
Terminal=false
Categories=Office;WordProcessor;Spreadsheet;Presentation;
MimeType=application/vnd.oasis.opendocument.text;application/vnd.oasis.opendocument.text-template;application/vnd.oasis.opendocument.spreadsheet;application/vnd.oasis.opendocument.spreadsheet-template;application/vnd.oasis.opendocument.presentation;application/vnd.oasis.opendocument.presentation-template;application/vnd.oasis.opendocument.graphics;application/vnd.openxmlformats-officedocument.wordprocessingml.document;application/vnd.openxmlformats-officedocument.wordprocessingml.template;application/vnd.ms-word.document.macroEnabled.12;application/msword;application/rtf;text/rtf;application/vnd.openxmlformats-officedocument.spreadsheetml.sheet;application/vnd.ms-excel.sheet.macroEnabled.12;application/vnd.ms-excel;application/vnd.openxmlformats-officedocument.presentationml.presentation;application/vnd.ms-powerpoint.presentation.macroEnabled.12;application/vnd.ms-powerpoint;text/csv;
StartupWMClass=osada-desktop
D

%post
update-desktop-database -q %{_datadir}/applications >/dev/null 2>&1 || :
touch --no-create %{_datadir}/icons/hicolor >/dev/null 2>&1 || :

%postun
update-desktop-database -q %{_datadir}/applications >/dev/null 2>&1 || :

%files
/opt/osada-desktop
%attr(4755, root, root) /opt/osada-desktop/chrome-sandbox
%{_bindir}/osada-desktop
%{_datadir}/applications/osada-desktop.desktop
%{_datadir}/applications/osada-office.desktop
%{_datadir}/icons/hicolor/scalable/apps/osada.svg
