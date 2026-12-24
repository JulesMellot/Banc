#!/bin/sh
# Gives an admin who forgot their password a new one, printed here. With
# --choose, asks for it in the terminal instead.
# Usage, in the container: banc-reset-password [--choose] [admin name]
set -eu

config=/run/banc/banc-server.toml
if [ "$#" -eq 2 ] && [ "$2" = --choose ]; then
  set -- --choose "$1"
fi
if [ "${1:-}" = --choose ]; then
  shift
  if [ "$#" -gt 1 ]; then
    echo "Usage: banc-reset-password --choose [admin name]" >&2
    echo "The password is asked for, never written on the command line." >&2
    exit 2
  fi
  set -- --choose ${1:+--admin "$1"}
elif [ "$#" -gt 0 ]; then
  set -- --admin "$1"
fi
exec /usr/local/bin/banc-server --config "$config" --reset-password "$@"
