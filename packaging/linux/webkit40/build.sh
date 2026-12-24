#!/bin/sh
# Builds the window for WebKitGTK 4.0. wry only knows the 4.1 interface: the
# same functions, over libsoup 3 instead of libsoup 2.4. The .pc files next to
# this script give the older libraries under the newer names, and missing.c
# writes the few functions that libsoup 2.4 does not have.
# Usage: build.sh <work folder> <command...>
set -eu
here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
mkdir -p "$1"
work=$(CDPATH= cd -- "$1" && pwd)
shift
# Cargo sees that the flags change, not that the file does.
missing="$work/missing-$(cksum <"$here/missing.c" | cut -d' ' -f1).o"
gcc -O2 -fPIC -Wall -Werror -c "$here/missing.c" -o "$missing" $(pkg-config --cflags libsoup-2.4)
# The bindings ask for a more recent GLib and GTK than the ones here, for
# functions that the window does not all use. The linker names those that are
# really missing: they are in missing.c.
for library in glib-2.0:2.70 gobject-2.0:2.70 gio-2.0:2.70 gio-unix-2.0:2.70 gmodule-2.0:2.70 \
  gdk-3.0:3.24 gdk-x11-3.0:3.24 gtk+-3.0:3.24; do
  name=${library%%:*}
  sed "s/^Version:.*/Version: ${library#*:}/" \
    "$(pkg-config --variable=pcfiledir "$name")/$name.pc" >"$work/$name.pc"
done
export PKG_CONFIG_PATH="$here:$work"
export RUSTFLAGS="-C link-arg=$missing"
# With a target, the flags leave the build scripts alone.
exec "$@" --target x86_64-unknown-linux-gnu
