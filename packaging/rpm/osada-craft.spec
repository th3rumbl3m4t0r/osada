# The Craft apps as osada uses them (deploy/craft/craft.sh rpm). The version is craft.lock's PIN:
# whatever changes in them, another PIN; an osada goes with one of them only.
%global debug_package %{nil}
%global __strip /bin/true
%global __brp_strip /bin/true
%global _build_id_links none

Name:           osada-craft
Version:        %{pin}
Release:        1%{?dist}
Summary:        WordCraft, GridCraft and DeckCraft for osada desktop: documents live with everyone in them
License:        (MIT OR Apache-2.0) AND AGPL-3.0-only AND OFL-1.1
URL:            https://wiki.th3rumbl3.com/desktop/
Source0:        osada-craft-%{version}.tar
ExclusiveArch:  x86_64
Recommends:     osada-desktop >= 0.4
Requires:       hicolor-icon-theme
# (what they load themselves, and rpm does not see: sonames, as every distribution names them)
Requires:       libxkbcommon.so.0()(64bit)
Requires:       (libEGL.so.1()(64bit) or libvulkan.so.1()(64bit))
Recommends:     libwayland-client libX11 libX11-xcb libxkbcommon-x11 libXcursor libXi libXrandr
Recommends:     mesa-dri-drivers mesa-vulkan-drivers xdg-desktop-portal

%description
The office of osada desktop: WordCraft (documents), GridCraft (spreadsheets) and DeckCraft
(presentations), native programs without a web engine or WebAssembly. A document of an osada opens in
them in the same live session as in a browser: everyone in it at once, saved by itself, one's own
documents also without a connection. They are ArtCraft's apps (%{tags}) with osada's part built in;
osada desktop starts them, and an ArtCraft installed here has its own settings and files.
The version is the one osada %{osada} goes with.

%package -n osada-office
Summary:        osada's office in the browser: WordCraft, GridCraft and DeckCraft for the server
BuildArch:      noarch

%description -n osada-office
What osada serves its people's browsers for documents, spreadsheets and presentations in Word's,
Excel's and PowerPoint's formats: WordCraft, GridCraft and DeckCraft, compiled to WebAssembly, with
osada's part built in. For the node that has the files (an edge relays them and keeps a copy). Without
it these formats open in LibreOffice, as the others do.

%prep
%setup -q

%install
install -d %{buildroot}%{_datadir}/osada/craft %{buildroot}%{_libexecdir}/osada-craft/%{pin}
cp -r craft/%{pin} %{buildroot}%{_datadir}/osada/craft/
install -m755 -t %{buildroot}%{_libexecdir}/osada-craft/%{pin} native/wordcraft native/gridcraft native/deckcraft
install -Dm644 -t %{buildroot}%{_datadir}/applications desktop/*.desktop
install -Dm644 -t %{buildroot}%{_datadir}/icons/hicolor/scalable/apps desktop/*.svg
find %{buildroot}%{_datadir} -type f -exec chmod 644 {} +

%files
%license licenses/*
%dir %{_libexecdir}/osada-craft
%{_libexecdir}/osada-craft/%{pin}
%{_datadir}/applications/io.github.th3rumbl3m4t0r.osada.*.desktop
%{_datadir}/icons/hicolor/scalable/apps/io.github.th3rumbl3m4t0r.osada.*.svg

%files -n osada-office
%license licenses/*
%dir %{_datadir}/osada
%dir %{_datadir}/osada/craft
%{_datadir}/osada/craft/%{pin}

%changelog
* Wed Dec 23 2026 th3rumbl3m4t0r <rumbling@example.org> - 1-1
- the first: WordCraft 0.22.0, GridCraft 0.20.0, DeckCraft 0.20.0 (osada 0.3.40)
