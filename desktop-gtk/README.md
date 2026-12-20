# osada desktop (GTK)

Your osada's files on this computer: a GTK 4 app in Rust (gtk-rs), no web engine of its own.
A file opens in a program here: locked in osada while open (WebDAV LOCK, refreshed every 4
minutes), every save up at once (PUT with the lock's token and the version it was made from), a
copy beside it when someone else took it meanwhile. Office files open in osada's office in the
system's default browser (or one named in the settings), with everyone in them at once. osada's
looks (src/theme.rs): x11 or modern, night or day, as the account has them in osada. osada in GNOME Files (a GIO
WebDAV mount), synced folders through osada-sync, mail and calendar with maildot.

    src/main.rs        the app, its actions, --background / --settings / --open-files
    src/files.rs       the files window
    src/open.rs        opening a file: osada's office, a program here, read only, a copy
    src/opened.rs      files open in programs here: the lock, saves going up, when they are done
    src/openwin.rs     the open files window
    src/settings.rs    the settings: pairing, the look, the browser, types, Files, autostart, osada-sync, maildot
    src/theme.rs       osada's looks (x11.css, skin.css): x11 / modern, night / day, the accent
    src/icons.rs       osada's icons (skin.css), drawn in the look's colours
    src/remote.rs      WebDAV and /api/desktop (ureq)
    src/sync.rs        osada-sync's commands
    src/debug.rs       the tests' socket (OSADA_DESKTOP_DEBUG)

Build: `cargo build --release` (gtk4-devel 4.14 or newer). Packages: `packaging/build-rpm.sh`
(EL 10, Fedora 44), `packaging/freebsd/pkg.sh` (FreeBSD 15). Tests, end to end against an osada
drop-in: `test/run.sh <binary or RPM> <osada binary> <osada-sync RPM>` (a container with headless
weston), `test/run-freebsd.sh` (the FreeBSD VM, Xvfb).

EL 9 (GTK 4.12) keeps desktop/ (0.2.5, Electron).
