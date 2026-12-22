#!/bin/sh
# Gives an admin who forgot their password a new one, printed here.
# Usage, in the container: banc-reset-password [admin name]
set -eu

config=/run/banc/banc-server.toml
if [ "$#" -gt 0 ]; then
  exec /usr/local/bin/banc-server --config "$config" --reset-password --admin "$1"
fi
exec /usr/local/bin/banc-server --config "$config" --reset-password
