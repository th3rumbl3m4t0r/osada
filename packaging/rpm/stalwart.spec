# Stalwart as released upstream (the x86_64 gnu build), for osada-mail: into /opt/stalwart as
# upstream's installer and osada-setup mail have it. One package for EL9 and EL10 (glibc 2.28+).
%global debug_package %{nil}
%global __strip /bin/true

Name:           stalwart
Version:        %{ver}
Release:        1.osada
Summary:        Stalwart, the mail and groupware server (JMAP, IMAP, SMTP, CalDAV, CardDAV, WebDAV)
License:        AGPL-3.0-only
URL:            https://stalw.art
# https://github.com/stalwartlabs/stalwart/releases/download/v%{version}/stalwart-x86_64-unknown-linux-gnu.tar.gz
Source0:        stalwart-x86_64-unknown-linux-gnu.tar.gz
ExclusiveArch:  x86_64
Requires(pre):  shadow-utils
# it panics at its start without the system's CA certificates
Requires:       ca-certificates

%description
Stalwart, an all-in-one mail and groupware server written in Rust, as its authors release it
(the program unchanged). Its sources: https://github.com/stalwartlabs/stalwart/tree/v%{version}.
osada-setup mail configures it (/opt/stalwart/etc) and starts it (stalwart.service).

%prep
%setup -q -c

%install
install -Dm755 stalwart %{buildroot}/opt/stalwart/bin/stalwart
install -d %{buildroot}/opt/stalwart/data %{buildroot}/opt/stalwart/etc %{buildroot}/opt/stalwart/logs

%pre
getent group stalwart >/dev/null || groupadd -r stalwart
getent passwd stalwart >/dev/null || useradd -r -g stalwart -d /opt/stalwart -s /sbin/nologin stalwart
# Stalwart 1.x does not read a 0.x store, and nothing converts it in place: over a 0.x that has its
# data, wait until stalwart-migrate has moved it (INSTALL.md, "Stalwart 0.16 to 1.x")
case "%{version}" in 0.*) new0=1 ;; *) new0=0 ;; esac
# (also over a binary osada-setup mail put there itself, without the package)
if [ $new0 = 0 ] && [ -x /opt/stalwart/bin/stalwart ]; then
    old=$(/opt/stalwart/bin/stalwart --version 2>/dev/null | grep -oE '[0-9]+\.[0-9]+' | head -1)
    case "$old" in 0.*)
        if [ -n "$(ls -A /opt/stalwart/data 2>/dev/null)" ] && [ ! -e /opt/stalwart/etc/v1-ready ]; then
            echo "stalwart %{version}: /opt/stalwart/data is Stalwart $old's, which %{version} cannot read." >&2
            echo "  Move it with stalwart-migrate first (INSTALL.md, \"Stalwart 0.16 to 1.x\"), then" >&2
            echo "  touch /opt/stalwart/etc/v1-ready and upgrade again. $old stays as it is." >&2
            exit 1
        fi ;;
    esac
fi
exit 0

%postun
if [ $1 -ge 1 ]; then systemctl try-restart stalwart.service >/dev/null 2>&1 || :; fi

%files
%dir %attr(750,stalwart,stalwart) /opt/stalwart
%dir %attr(755,stalwart,stalwart) /opt/stalwart/bin
%attr(755,stalwart,stalwart) /opt/stalwart/bin/stalwart
%dir %attr(750,stalwart,stalwart) /opt/stalwart/data
%dir %attr(750,stalwart,stalwart) /opt/stalwart/etc
%dir %attr(750,stalwart,stalwart) /opt/stalwart/logs

%changelog
* Sun Dec 20 2026 osada <packages@repo.th3rumbl3.com> - 1.3.1-1.osada
- upstream's 1.3.1 for new installations; it does not replace a 0.x that still has its 0.x store
  (stalwart-migrate first, then /opt/stalwart/etc/v1-ready)
* Tue Nov 24 2026 osada <packages@repo.th3rumbl3.com> - 0.16.27-1.osada
- upstream's 0.16.27, for osada-mail
