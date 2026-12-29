# Built from programs that are ready: nothing to compile, nothing to strip.
%global debug_package %{nil}
%global __os_install_post %{nil}
%global _build_id_links none
# Only one of the two windows finds its WebKitGTK: see the Requires below.
%global __requires_exclude_from ^/opt/banc/package/banc-app-webkit.*$

Name: banc
Version: %{banc_version}
Release: 1
Summary: DaVinci Resolve workstations of an editing team
License: PolyForm-Noncommercial-1.0.0
URL: https://github.com/JulesMellot/Banc
Vendor: Banc
Packager: Banc (https://github.com/JulesMellot/Banc)
Requires: (libwebkit2gtk-4.1.so.0()(64bit) or libwebkit2gtk-4.0.so.37()(64bit))
Requires: systemd
Requires: desktop-file-utils
Requires: ca-certificates
Recommends: polkit
Recommends: python3
Recommends: libnotify

%description
The service, the window and the tray icon of Banc. After the installation,
open Banc and paste the address of the server and the key.

%install
cp -a %{banc_files}/. %{buildroot}/

%post
/opt/banc/package/banc-agent package-setup

%preun
# 0: the package leaves. 1: another version takes its place.
if [ "$1" = 0 ]; then
  /opt/banc/package/banc-agent package-remove || :
fi

%postun
if [ "$1" = 0 ]; then
  if [ -d /run/systemd/system ]; then
    systemctl daemon-reload || :
  fi
  if [ -d /var/lib/banc ]; then
    echo "Banc: /var/lib/banc is kept. Delete it by hand to make this machine leave the team."
  fi
fi

%files
%defattr(-,root,root,-)
%dir /opt/banc
/opt/banc/package
/usr/lib/systemd/system/banc-agent.service
/usr/share/applications/com.banc.app.desktop
/usr/share/icons/hicolor/*/apps/com.banc.app.png
/etc/xdg/autostart/com.banc.session.desktop
