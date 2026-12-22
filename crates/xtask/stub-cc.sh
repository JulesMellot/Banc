#!/bin/sh
# Stands in for the C compiler and the archiver of another OS, for
# `cargo xtask check cross-clippy`. Clippy never links, so the C code that
# build scripts compile (ring, SQLite) only has to leave a file behind.
while [ $# -gt 0 ]; do
  case "$1" in
    -o) shift; : > "$1" ;;
    -Fo* | /Fo*) : > "${1#?Fo}" ;;
    -out:* | -OUT:* | /out:* | /OUT:*) : > "${1#*:}" ;;
    *.a) : > "$1" ;;
  esac
  shift
done
