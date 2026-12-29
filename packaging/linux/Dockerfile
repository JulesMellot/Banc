# The systems the Linux programs are built on, and nothing of Banc: build.sh
# mounts the repository and the Rust toolchain. A program runs on the C
# library it was built with and on the later ones, so each is the oldest
# system that has what is needed.

# Rocky Linux 8: the system Blackmagic asks for. Its WebKitGTK only has the
# 4.0 interface.
FROM rockylinux/rockylinux:8 AS el8
RUN dnf -q -y install gcc gcc-c++ make pkgconf-pkg-config webkit2gtk3-devel gtk3-devel \
    librsvg2-devel rpm-build && dnf clean all

# Ubuntu 22.04: the oldest system with the 4.1 interface.
FROM ubuntu:22.04 AS webkit41
# An image does not need every file to be on the disk before the next one.
RUN echo force-unsafe-io >/etc/dpkg/dpkg.cfg.d/unsafe-io
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    gcc g++ make pkg-config libc6-dev libwebkit2gtk-4.1-dev librsvg2-dev \
  && rm -rf /var/lib/apt/lists/*

# ---------------------------------------------------------- for smoke-test.sh
# The systems the packages are tried on, with systemd and what a desktop has.
# The dependencies are there already: the test installs without a network.

FROM rockylinux/rockylinux:8 AS test-el8
RUN dnf -q -y install systemd dbus-daemon dbus-x11 procps-ng python3 xdg-utils desktop-file-utils \
    webkit2gtk3 xorg-x11-server-Xvfb && dnf clean all

FROM rockylinux/rockylinux:9 AS test-el9
RUN dnf -q -y install systemd dbus-daemon dbus-x11 procps-ng python3 xdg-utils desktop-file-utils \
    webkit2gtk3 xorg-x11-server-Xvfb && dnf clean all

FROM fedora:latest AS test-fedora
RUN dnf -q -y install systemd dbus-daemon dbus-x11 procps-ng python3 xdg-utils desktop-file-utils \
    webkit2gtk4.1 xorg-x11-server-Xvfb && dnf clean all

FROM ubuntu:22.04 AS test-ubuntu
RUN echo force-unsafe-io >/etc/dpkg/dpkg.cfg.d/unsafe-io
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    systemd systemd-sysv dbus dbus-x11 procps python3 xdg-utils desktop-file-utils libwebkit2gtk-4.1-0 xvfb
RUN DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends ca-certificates xauth

FROM debian:12 AS test-debian
RUN echo force-unsafe-io >/etc/dpkg/dpkg.cfg.d/unsafe-io
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    systemd systemd-sysv dbus dbus-x11 procps python3 xdg-utils desktop-file-utils libwebkit2gtk-4.1-0 xvfb
RUN DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends ca-certificates xauth
