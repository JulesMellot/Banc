#!/bin/sh
# Tells whether direct links are possible from this container, with no open
# port: whether UDP goes out, and whether two services outside see the same
# port. Changes nothing, and the server may run meanwhile.
# Usage, in the container: banc-check-udp
set -eu

config=/run/banc/banc-server.toml
if [ -r "$config" ]; then
  set -- --config "$config"
fi
exec /usr/local/bin/banc-server --check-udp "$@"
